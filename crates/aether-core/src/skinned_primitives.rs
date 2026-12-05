//! Pure-Rust procedural skinned mesh blueprints for humanoid, quadruped, mech, and FPS weapon rigs.
//!
//! Generates smooth multi-bone weighted meshes attached directly to any [`Skeleton`]'s bind pose
//! (`skeleton.compute_world_matrices(&skeleton.rest_poses())`), complete with orthonormal tangents,
//! accurate bounding boxes, optional [`CharacterDna`] anthropometric scaling, and sparse 52-channel
//! ARKit/FACS facial morph target deltas.

use crate::animation::Skeleton;
use crate::metahuman::CharacterDna;
use glam::{Quat, Vec3};
use std::collections::HashSet;
use std::f32::consts::{PI, TAU};

// ============================================================================
// Public Skinned Mesh Blueprint Data Model
// ============================================================================

/// Sparse per-vertex morph target delta for a single ARKit/FACS blendshape channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkinnedMorphDelta {
    pub channel: u16,
    pub vertex_index: u32,
    pub pos_delta: [f32; 3],
    pub normal_delta: [f32; 3],
}

/// Pure-Rust GPU-agnostic skinned mesh blueprint ready for CPU LBS or GPU vertex buffer upload.
#[derive(Clone, Debug, PartialEq)]
pub struct SkinnedMeshBlueprint {
    pub name: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub morph_deltas: Vec<SkinnedMorphDelta>,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
}

impl SkinnedMeshBlueprint {
    /// Convert this blueprint's sparse ARKit/FACS `morph_deltas` into a generic named [`crate::morph::MorphTargetSet`].
    pub fn to_morph_target_set(&self) -> crate::morph::MorphTargetSet {
        crate::morph::MorphTargetSet::from_skinned_blueprint(self)
    }
}

// ============================================================================
// Internal Sanitization & Skinning Helpers
// ============================================================================

#[inline]
fn sanitize_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

#[inline]
fn sanitize_clamp(v: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    sanitize_f32(v, fallback).clamp(lo, hi)
}

#[inline]
fn sanitize_vec3(v: Vec3) -> Vec3 {
    Vec3::new(
        sanitize_f32(v.x, 0.0),
        sanitize_f32(v.y, 0.0),
        sanitize_f32(v.z, 0.0),
    )
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let span = edge1 - edge0;
    if span.abs() < 1.0e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / span).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Orthonormal frame `(right, forward, up_axis)` with `right.cross(forward) == up_axis`.
fn orthonormal_basis(axis: Vec3) -> (Vec3, Vec3, Vec3) {
    let up = sanitize_vec3(axis).normalize_or_zero();
    let up = if up.length_squared() > 0.5 {
        up
    } else {
        Vec3::Y
    };
    let ref_v = if up.x.abs() < 0.85 { Vec3::X } else { Vec3::Z };
    let right = ref_v.cross(up).normalize();
    let forward = up.cross(right).normalize();
    // Ensure right x forward == up (right-handed).
    let right = forward.cross(up).normalize();
    let forward = up.cross(right).normalize();
    (right, forward, up)
}

/// Bone weighting policy for a procedural primitive.
#[derive(Clone, Copy, Debug)]
enum SkinningSpec {
    /// 100% rigid attachment to a single bone.
    Rigid(usize),
    /// Smooth Hermite transition along parameter `t in [0, 1]` from `bone_a` to `bone_b`.
    Segment {
        bone_a: usize,
        bone_b: usize,
        blend_start: f32,
        blend_end: f32,
    },
    /// Smooth 3-bone transition along `t in [0, 1]` (`prev` near `0`, `mid` in center, `next` near `1`).
    Chain3 {
        prev: usize,
        mid: usize,
        next: usize,
    },
    /// Fixed 4-bone blend weights.
    Fixed([usize; 4], [f32; 4]),
}

impl SkinningSpec {
    fn evaluate(self, t: f32) -> ([usize; 4], [f32; 4]) {
        let t = sanitize_clamp(t, 0.0, 1.0, 0.5);
        match self {
            SkinningSpec::Rigid(b) => ([b, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
            SkinningSpec::Segment {
                bone_a,
                bone_b,
                blend_start,
                blend_end,
            } => {
                if bone_a == bone_b {
                    return ([bone_a, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
                }
                let w_b = smoothstep(blend_start, blend_end, t);
                let w_a = 1.0 - w_b;
                ([bone_a, bone_b, 0, 0], [w_a, w_b, 0.0, 0.0])
            }
            SkinningSpec::Chain3 { prev, mid, next } => {
                let w_prev = (1.0 - smoothstep(0.0, 0.35, t)) * 0.45;
                let w_next = smoothstep(0.65, 1.0, t) * 0.45;
                let w_mid = (1.0 - w_prev - w_next).max(0.1);
                ([mid, prev, next, 0], [w_mid, w_prev, w_next, 0.0])
            }
            SkinningSpec::Fixed(j, w) => (j, w),
        }
    }
}

/// Internal builder assembling smooth skinned primitives and sparse morph target deltas.
struct SkinnedMeshBuilder {
    name: String,
    max_joints: usize,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    tangents: Vec<[f32; 4]>,
    indices: Vec<u32>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
    morph_deltas: Vec<SkinnedMorphDelta>,
    bounds_min: Vec3,
    bounds_max: Vec3,
}

impl SkinnedMeshBuilder {
    fn new(name: impl Into<String>, joint_count: usize) -> Self {
        Self {
            name: name.into(),
            max_joints: joint_count.max(1),
            positions: Vec::with_capacity(2048),
            normals: Vec::with_capacity(2048),
            uvs: Vec::with_capacity(2048),
            tangents: Vec::with_capacity(2048),
            indices: Vec::with_capacity(6144),
            joints: Vec::with_capacity(2048),
            weights: Vec::with_capacity(2048),
            morph_deltas: Vec::new(),
            bounds_min: Vec3::splat(f32::INFINITY),
            bounds_max: Vec3::splat(f32::NEG_INFINITY),
        }
    }

    fn normalize_skin(&self, raw_joints: [usize; 4], raw_weights: [f32; 4]) -> ([u16; 4], [f32; 4]) {
        let mut j_out = [0u16; 4];
        let mut w_out = [0.0f32; 4];
        let max_idx = self.max_joints - 1;
        let mut count = 0usize;

        // Deduplicate joint indices and sanitize weights.
        for i in 0..4 {
            let w = sanitize_f32(raw_weights[i], 0.0);
            if w <= 1.0e-6 {
                continue;
            }
            let j = raw_joints[i].min(max_idx) as u16;
            if let Some(pos) = (0..count).find(|&k| j_out[k] == j) {
                w_out[pos] += w;
            } else if count < 4 {
                j_out[count] = j;
                w_out[count] = w;
                count += 1;
            }
        }

        let sum: f32 = w_out.iter().sum();
        if sum > 1.0e-6 && sum.is_finite() {
            let inv = 1.0 / sum;
            for w in &mut w_out {
                *w *= inv;
            }
        } else {
            j_out = [raw_joints[0].min(max_idx) as u16, 0, 0, 0];
            w_out = [1.0, 0.0, 0.0, 0.0];
        }
        (j_out, w_out)
    }

    fn push_vertex(
        &mut self,
        pos: Vec3,
        normal: Vec3,
        uv: [f32; 2],
        tangent_hint: Vec3,
        raw_joints: [usize; 4],
        raw_weights: [f32; 4],
    ) -> u32 {
        let p = sanitize_vec3(pos);
        let mut n = sanitize_vec3(normal).normalize_or_zero();
        if n.length_squared() < 0.5 {
            n = Vec3::Y;
        }
        let t_hint = sanitize_vec3(tangent_hint);
        let mut t = t_hint - n * n.dot(t_hint);
        if t.length_squared() < 1.0e-8 {
            let ref_axis = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Z };
            t = ref_axis.cross(n);
        }
        t = t.normalize();

        let u = sanitize_f32(uv[0], 0.0);
        let v = sanitize_f32(uv[1], 0.0);
        let (j, w) = self.normalize_skin(raw_joints, raw_weights);

        let idx = self.positions.len() as u32;
        self.positions.push(p.to_array());
        self.normals.push(n.to_array());
        self.uvs.push([u, v]);
        self.tangents.push([t.x, t.y, t.z, 1.0]);
        self.joints.push(j);
        self.weights.push(w);

        self.bounds_min = self.bounds_min.min(p);
        self.bounds_max = self.bounds_max.max(p);
        idx
    }

    #[inline]
    fn push_tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.push(a);
        self.indices.push(b);
        self.indices.push(c);
    }

    fn add_morph_delta(
        &mut self,
        channel: u16,
        vertex_index: u32,
        pos_delta: Vec3,
        normal_delta: Vec3,
    ) {
        if channel >= 52 || (vertex_index as usize) >= self.positions.len() {
            return;
        }
        let pd = sanitize_vec3(pos_delta);
        let nd = sanitize_vec3(normal_delta);
        if pd.length_squared() < 1.0e-10 && nd.length_squared() < 1.0e-10 {
            return;
        }
        self.morph_deltas.push(SkinnedMorphDelta {
            channel,
            vertex_index,
            pos_delta: pd.to_array(),
            normal_delta: nd.to_array(),
        });
    }

    /// Add a smooth multi-ring tapered capsule/tube between `start` and `end` with elliptical cross-section.
    ///
    /// `radius_start` and `radius_end` specify `(rx, rz)` in the local `(right, forward)` plane.
    /// `mid_bulge` adds a subtle anatomical belly/muscle bulge at `t = 0.5` (`1.0` = linear taper).
    #[allow(clippy::too_many_arguments)]
    fn add_tapered_capsule(
        &mut self,
        start: Vec3,
        end: Vec3,
        radius_start: [f32; 2],
        radius_end: [f32; 2],
        mid_bulge: f32,
        rings: usize,
        slices: usize,
        cap_ends: bool,
        skin: SkinningSpec,
    ) {
        let p0 = sanitize_vec3(start);
        let p1 = sanitize_vec3(end);
        let delta = p1 - p0;
        let len = delta.length();
        let rx0 = sanitize_f32(radius_start[0], 0.03).max(0.003);
        let rz0 = sanitize_f32(radius_start[1], 0.03).max(0.003);
        let rx1 = sanitize_f32(radius_end[0], 0.03).max(0.003);
        let rz1 = sanitize_f32(radius_end[1], 0.03).max(0.003);
        let bulge = sanitize_clamp(mid_bulge, 0.5, 2.0, 1.0);
        let slices = slices.max(6);
        let rings = rings.max(2);

        if len < 1.0e-4 {
            let r = Vec3::new((rx0 + rx1) * 0.5, (rx0 + rx1) * 0.5, (rz0 + rz1) * 0.5);
            self.add_uv_sphere(p0, r, Quat::IDENTITY, 8, slices, skin);
            return;
        }

        let dir = delta / len;
        let (right, forward, up) = orthonormal_basis(dir);

        // Build axial profile stations: (center_along_axis, rx, rz, axis_normal_z, t_skin)
        let mut stations: Vec<(f32, f32, f32, f32, f32)> = Vec::with_capacity(rings + 7);
        let cap_steps = if cap_ends { 2usize } else { 0usize };
        let cap_len0 = (rx0.min(rz0) * 0.65).min(len * 0.35);
        let cap_len1 = (rx1.min(rz1) * 0.65).min(len * 0.35);

        if cap_ends {
            // Bottom pole + cap rings
            stations.push((-cap_len0, 0.0005, 0.0005, -1.0, 0.0));
            for k in 1..=cap_steps {
                let a = (k as f32 / (cap_steps + 1) as f32) * (PI * 0.5);
                let sin_a = a.sin();
                let cos_a = a.cos();
                stations.push((-cap_len0 * cos_a, rx0 * sin_a, rz0 * sin_a, -cos_a, 0.0));
            }
        }

        for r in 0..=rings {
            let t = r as f32 / rings as f32;
            let belly = 1.0 + (bulge - 1.0) * (t * PI).sin();
            let rx = (rx0 + (rx1 - rx0) * t) * belly;
            let rz = (rz0 + (rz1 - rz0) * t) * belly;
            stations.push((len * t, rx, rz, 0.0, t));
        }

        if cap_ends {
            for k in 1..=cap_steps {
                let a = (k as f32 / (cap_steps + 1) as f32) * (PI * 0.5);
                let sin_a = a.sin();
                let cos_a = a.cos();
                stations.push((
                    len + cap_len1 * sin_a,
                    rx1 * cos_a,
                    rz1 * cos_a,
                    sin_a,
                    1.0,
                ));
            }
            stations.push((len + cap_len1, 0.0005, 0.0005, 1.0, 1.0));
        }

        let base_vert = self.positions.len() as u32;
        let stride = (slices + 1) as u32;
        let n_stations = stations.len();

        for (si, &(z_off, rx, rz, nz, t_skin)) in stations.iter().enumerate() {
            let center = p0 + up * z_off;
            let v_coord = si as f32 / (n_stations.saturating_sub(1).max(1)) as f32;
            let (j_raw, w_raw) = skin.evaluate(t_skin);

            for sl in 0..=slices {
                let u_coord = sl as f32 / slices as f32;
                let theta = u_coord * TAU;
                let ct = theta.cos();
                let st = theta.sin();

                let offset = right * (rx * ct) + forward * (rz * st);
                let pos = center + offset;

                let radial_n = if rx > 1.0e-3 && rz > 1.0e-3 {
                    (right * (ct / rx) + forward * (st / rz)).normalize_or_zero()
                } else {
                    right * ct + forward * st
                };
                let normal = (radial_n * (1.0 - nz.abs()).max(0.05) + up * nz).normalize_or_zero();
                let tangent = (-right * st + forward * ct).normalize_or_zero();

                self.push_vertex(pos, normal, [u_coord, v_coord], tangent, j_raw, w_raw);
            }
        }

        for si in 0..(n_stations - 1) {
            let row0 = base_vert + (si as u32) * stride;
            let row1 = row0 + stride;
            for sl in 0..slices {
                let s0 = sl as u32;
                let a = row0 + s0;
                let b = row0 + s0 + 1;
                let c = row1 + s0 + 1;
                let d = row1 + s0;
                self.push_tri(a, b, c);
                self.push_tri(a, c, d);
            }
        }
    }

    /// Add a subdivided UV ellipsoid/sphere. Returns `(start_vertex, end_vertex)` range.
    fn add_uv_sphere(
        &mut self,
        center: Vec3,
        radii: Vec3,
        rot: Quat,
        stacks: usize,
        slices: usize,
        skin: SkinningSpec,
    ) -> (u32, u32) {
        let c = sanitize_vec3(center);
        let r = Vec3::new(
            sanitize_f32(radii.x, 0.05).max(0.003),
            sanitize_f32(radii.y, 0.05).max(0.003),
            sanitize_f32(radii.z, 0.05).max(0.003),
        );
        let q = if rot.is_finite() && rot.length_squared() > 0.5 {
            rot.normalize()
        } else {
            Quat::IDENTITY
        };
        let stacks = stacks.max(6);
        let slices = slices.max(8);

        let start_vert = self.positions.len() as u32;
        let stride = (slices + 1) as u32;

        for st in 0..=stacks {
            let v_coord = st as f32 / stacks as f32;
            let phi = v_coord * PI;
            let sin_p = phi.sin();
            let cos_p = phi.cos();
            // t_skin runs 0 at bottom (-Y) to 1 at top (+Y).
            let t_skin = 1.0 - v_coord;
            let (j_raw, w_raw) = skin.evaluate(t_skin);

            for sl in 0..=slices {
                let u_coord = sl as f32 / slices as f32;
                let theta = u_coord * TAU;
                let sin_t = theta.sin();
                let cos_t = theta.cos();

                let unit = Vec3::new(sin_p * cos_t, cos_p, sin_p * sin_t);
                let local_pos = unit * r;
                let local_n = Vec3::new(unit.x / r.x, unit.y / r.y, unit.z / r.z).normalize_or_zero();
                let local_t = Vec3::new(-sin_t, 0.0, cos_t);

                let pos = c + q * local_pos;
                let normal = q * local_n;
                let tangent = q * local_t;

                self.push_vertex(pos, normal, [u_coord, v_coord], tangent, j_raw, w_raw);
            }
        }

        for st in 0..stacks {
            let row0 = start_vert + (st as u32) * stride;
            let row1 = row0 + stride;
            for sl in 0..slices {
                let s0 = sl as u32;
                let a = row0 + s0;
                let b = row0 + s0 + 1;
                let c = row1 + s0 + 1;
                let d = row1 + s0;
                self.push_tri(a, b, c);
                self.push_tri(a, c, d);
            }
        }

        let end_vert = self.positions.len() as u32;
        (start_vert, end_vert)
    }

    /// Add a watertight bevelled armored box with smooth-chamfered edges and outward CCW winding.
    fn add_bevelled_box(
        &mut self,
        center: Vec3,
        half_extents: Vec3,
        rot: Quat,
        bevel_ratio: f32,
        subdiv: usize,
        skin: SkinningSpec,
    ) {
        let c = sanitize_vec3(center);
        let he = Vec3::new(
            sanitize_f32(half_extents.x, 0.05).max(0.004),
            sanitize_f32(half_extents.y, 0.05).max(0.004),
            sanitize_f32(half_extents.z, 0.05).max(0.004),
        );
        let q = if rot.is_finite() && rot.length_squared() > 0.5 {
            rot.normalize()
        } else {
            Quat::IDENTITY
        };
        let min_he = he.x.min(he.y).min(he.z);
        let bevel = (min_he * sanitize_clamp(bevel_ratio, 0.02, 0.45, 0.16)).max(0.001);
        let inner = (he - Vec3::splat(bevel)).max(Vec3::splat(1.0e-4));
        let subdiv = subdiv.clamp(2, 8);

        // 6 faces: (normal, u_axis, v_axis) with u x v == normal.
        const FACES: [(Vec3, Vec3, Vec3); 6] = [
            (Vec3::X, Vec3::NEG_Z, Vec3::Y),
            (Vec3::NEG_X, Vec3::Z, Vec3::Y),
            (Vec3::Y, Vec3::X, Vec3::NEG_Z),
            (Vec3::NEG_Y, Vec3::X, Vec3::Z),
            (Vec3::Z, Vec3::X, Vec3::Y),
            (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
        ];

        // Non-uniform grid coordinates concentrating vertices near the bevel transitions.
        let mut grid_t = Vec::with_capacity(subdiv + 1);
        for i in 0..=subdiv {
            grid_t.push(-1.0 + 2.0 * (i as f32 / subdiv as f32));
        }

        let stride = (subdiv + 1) as u32;
        for &(face_n, u_axis, v_axis) in &FACES {
            let base_vert = self.positions.len() as u32;
            for (iy, &gy) in grid_t.iter().enumerate() {
                let v_uv = iy as f32 / subdiv as f32;
                for (ix, &gx) in grid_t.iter().enumerate() {
                    let u_uv = ix as f32 / subdiv as f32;
                    let cube_unit = face_n + u_axis * gx + v_axis * gy;
                    let p_cube = cube_unit * he;
                    let clamped = p_cube.clamp(-inner, inner);
                    let delta = p_cube - clamped;
                    let (local_p, local_n) = if delta.length_squared() > 1.0e-10 {
                        let dn = delta.normalize();
                        (clamped + dn * bevel, dn)
                    } else {
                        (p_cube, face_n)
                    };

                    // Map local Y from [-he.y, +he.y] to [0, 1] for segment skinning.
                    let t_skin = ((local_p.y / he.y) * 0.5 + 0.5).clamp(0.0, 1.0);
                    let (j_raw, w_raw) = skin.evaluate(t_skin);

                    let pos = c + q * local_p;
                    let normal = q * local_n;
                    let tangent = q * u_axis;

                    self.push_vertex(pos, normal, [u_uv, v_uv], tangent, j_raw, w_raw);
                }
            }

            for iy in 0..subdiv {
                let row0 = base_vert + (iy as u32) * stride;
                let row1 = row0 + stride;
                for ix in 0..subdiv {
                    let x0 = ix as u32;
                    let a = row0 + x0;
                    let b = row0 + x0 + 1;
                    let c = row1 + x0 + 1;
                    let d = row1 + x0;
                    self.push_tri(a, b, c);
                    self.push_tri(a, c, d);
                }
            }
        }
    }

    fn finish(self) -> SkinnedMeshBlueprint {
        let (bounds_min, bounds_max) = if self.positions.is_empty() {
            ([0.0; 3], [0.0; 3])
        } else {
            (self.bounds_min.to_array(), self.bounds_max.to_array())
        };
        SkinnedMeshBlueprint {
            name: self.name,
            positions: self.positions,
            normals: self.normals,
            uvs: self.uvs,
            tangents: self.tangents,
            indices: self.indices,
            joints: self.joints,
            weights: self.weights,
            morph_deltas: self.morph_deltas,
            bounds_min,
            bounds_max,
        }
    }
}

// ============================================================================
// Skeleton Query & Bone Name Matching Helpers
// ============================================================================

fn normalize_bone_key(name: &str) -> String {
    let trimmed = name.trim();
    let stripped = trimmed
        .rsplit_once(':')
        .map(|(_, rhs)| rhs)
        .unwrap_or(trimmed);
    stripped
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn bind_world_positions(skeleton: &Skeleton) -> Vec<Vec3> {
    let world = skeleton.compute_world_matrices(&skeleton.rest_poses());
    world
        .into_iter()
        .map(|m| sanitize_vec3(m.transform_point3(Vec3::ZERO)))
        .collect()
}

fn find_bone(skeleton: &Skeleton, aliases: &[&str]) -> Option<usize> {
    for (idx, joint) in skeleton.joints.iter().enumerate() {
        let key = normalize_bone_key(&joint.name);
        if aliases.iter().any(|&a| key == a) {
            return Some(idx);
        }
    }
    None
}

fn find_bone_contains(skeleton: &Skeleton, needles: &[&str]) -> Option<usize> {
    for (idx, joint) in skeleton.joints.iter().enumerate() {
        let key = normalize_bone_key(&joint.name);
        if needles.iter().any(|&n| key.contains(n)) {
            return Some(idx);
        }
    }
    None
}

fn skeleton_height_scale(positions: &[Vec3], reference_height: f32) -> f32 {
    if positions.is_empty() {
        return 1.0;
    }
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for p in positions {
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    let span = (max_y - min_y).max(0.25);
    (span / reference_height).clamp(0.35, 3.0)
}

fn add_fallback_uncovered_bones(
    builder: &mut SkinnedMeshBuilder,
    skeleton: &Skeleton,
    positions: &[Vec3],
    covered: &HashSet<(usize, usize)>,
    skip_bones: &HashSet<usize>,
    radius: f32,
) {
    for (child_idx, joint) in skeleton.joints.iter().enumerate() {
        if skip_bones.contains(&child_idx) {
            continue;
        }
        let Some(parent_idx) = joint.parent else {
            continue;
        };
        if parent_idx >= positions.len() || covered.contains(&(parent_idx, child_idx)) {
            continue;
        }
        let p0 = positions[parent_idx];
        let p1 = positions[child_idx];
        if (p1 - p0).length() < 0.025 {
            continue;
        }
        builder.add_tapered_capsule(
            p0,
            p1,
            [radius, radius],
            [radius * 0.82, radius * 0.82],
            1.04,
            5,
            10,
            true,
            SkinningSpec::Segment {
                bone_a: parent_idx,
                bone_b: child_idx,
                blend_start: 0.15,
                blend_end: 0.85,
            },
        );
    }
}

// ============================================================================
// Humanoid Head Sculpting & 52-Channel ARKit/FACS Morph Target Generation
// ============================================================================

/// Build an anatomically sculpted humanoid head with brow, eyes, nose, cheeks, lips, and jaw,
/// and populate sparse ARKit facial morph deltas matching `crate::character_ai::FACS_CHANNELS`.
fn build_humanoid_head_and_morphs(
    builder: &mut SkinnedMeshBuilder,
    head_idx: usize,
    neck_idx: Option<usize>,
    jaw_idx: Option<usize>,
    head_pos: Vec3,
    scale: f32,
    dna: Option<&CharacterDna>,
) {
    let jaw_w = dna
        .map(|d| sanitize_clamp(d.jaw_width, 0.0, 1.0, 0.5))
        .unwrap_or(0.5);
    let cheek_h = dna
        .map(|d| sanitize_clamp(d.cheekbone_height, 0.0, 1.0, 0.5))
        .unwrap_or(0.5);
    let nose_b = dna
        .map(|d| sanitize_clamp(d.nose_bridge, 0.0, 1.0, 0.5))
        .unwrap_or(0.5);
    let brow_r = dna
        .map(|d| sanitize_clamp(d.brow_ridge, 0.0, 1.0, 0.5))
        .unwrap_or(0.5);

    let head_center = head_pos + Vec3::new(0.0, 0.040 * scale, 0.010 * scale);
    let radii = Vec3::new(
        (0.084 + (jaw_w - 0.5) * 0.014) * scale,
        0.112 * scale,
        0.098 * scale,
    );

    let stacks = 22usize;
    let slices = 28usize;
    let start_vert = builder.positions.len() as u32;
    let stride = (slices + 1) as u32;

    // Store normalized local coordinates (nx, ny, nz) for morph delta synthesis.
    let mut local_coords: Vec<(u32, Vec3)> = Vec::with_capacity((stacks + 1) * (slices + 1));

    for st in 0..=stacks {
        let v_coord = st as f32 / stacks as f32;
        let phi = v_coord * PI;
        let sin_p = phi.sin();
        let cos_p = phi.cos();

        for sl in 0..=slices {
            let u_coord = sl as f32 / slices as f32;
            let theta = u_coord * TAU;
            let sin_t = theta.sin();
            let cos_t = theta.cos();

            // Unit sphere coordinates: +Y up, +Z front, -X left, +X right.
            let ux = sin_p * cos_t;
            let uy = cos_p;
            let uz = sin_p * sin_t;
            let unit = Vec3::new(ux, uy, uz);

            // Subtle anatomical head sculpting in local space.
            let mut p = unit * radii;
            // Taper lower jaw & chin slightly
            if uy < -0.15 {
                let jaw_t = ((-uy - 0.15) / 0.85).clamp(0.0, 1.0);
                let taper = 1.0 - jaw_t * (0.28 - (jaw_w - 0.5) * 0.10);
                p.x *= taper;
                if uz > 0.2 {
                    // Slight forward chin projection
                    p.z += jaw_t * (1.0 - ux.abs()).max(0.0) * 0.012 * scale;
                }
            }
            // Brow ridge protrusion
            if uz > 0.35 {
                let brow_mask = (-(uy - 0.28).powi(2) / 0.018).exp()
                    * (-(ux.abs() - 0.28).powi(2) / 0.14).exp();
                p.z += brow_mask * (0.008 + brow_r * 0.006) * scale;

                // Eye socket subtle indentation
                let eye_l = (-(ux + 0.32).powi(2) / 0.025 - (uy - 0.10).powi(2) / 0.018).exp();
                let eye_r = (-(ux - 0.32).powi(2) / 0.025 - (uy - 0.10).powi(2) / 0.018).exp();
                p.z -= (eye_l + eye_r) * 0.008 * scale;

                // Nose bridge & tip protrusion
                let nose_mask = (-(ux * ux) / 0.018).exp()
                    * (-(uy + 0.05).powi(2) / 0.032).exp()
                    * smoothstep(0.55, 0.85, uz);
                p.z += nose_mask * (0.020 + nose_b * 0.010) * scale;

                // Cheekbone contour
                let cheek_y = -0.08 + (cheek_h - 0.5) * 0.08;
                let cheek_l = (-(ux + 0.50).powi(2) / 0.05 - (uy - cheek_y).powi(2) / 0.04).exp();
                let cheek_r = (-(ux - 0.50).powi(2) / 0.05 - (uy - cheek_y).powi(2) / 0.04).exp();
                p.x += (cheek_r - cheek_l) * 0.006 * scale;
                p.z += (cheek_l + cheek_r) * 0.006 * scale;

                // Lip contour
                let lip_mask = (-(ux * ux) / 0.08).exp()
                    * (-(uy + 0.34).powi(2) / 0.012).exp()
                    * smoothstep(0.5, 0.8, uz);
                p.z += lip_mask * 0.008 * scale;
            }

            let normal = Vec3::new(unit.x / radii.x, unit.y / radii.y, unit.z / radii.z)
                .normalize_or_zero();
            let tangent = Vec3::new(-sin_t, 0.0, cos_t);

            // Smooth skinning: blend bottom of skull into neck, lower jaw into optional jaw bone.
            let mut j_raw = [head_idx, 0, 0, 0];
            let mut w_raw = [1.0f32, 0.0, 0.0, 0.0];
            if let Some(neck) = neck_idx {
                if uy < -0.55 {
                    let w_neck = smoothstep(-0.55, -0.95, uy) * 0.45;
                    j_raw[1] = neck;
                    w_raw[1] = w_neck;
                    w_raw[0] = 1.0 - w_neck;
                }
            }
            if let Some(jaw) = jaw_idx {
                if uy < -0.26 && uz > 0.15 {
                    let w_jaw = smoothstep(-0.26, -0.65, uy) * smoothstep(0.15, 0.55, uz) * 0.75;
                    j_raw[2] = jaw;
                    w_raw[2] = w_jaw;
                    w_raw[0] = (w_raw[0] - w_jaw).max(0.15);
                }
            }

            let vid = builder.push_vertex(head_center + p, normal, [u_coord, v_coord], tangent, j_raw, w_raw);
            local_coords.push((vid, unit));
        }
    }

    for st in 0..stacks {
        let row0 = start_vert + (st as u32) * stride;
        let row1 = row0 + stride;
        for sl in 0..slices {
            let s0 = sl as u32;
            let a = row0 + s0;
            let b = row0 + s0 + 1;
            let c = row1 + s0 + 1;
            let d = row1 + s0;
            builder.push_tri(a, b, c);
            builder.push_tri(a, c, d);
        }
    }

    // Generate sparse ARKit facial morph deltas on front-facing head vertices (uz > 0.25).
    // Indices match `crate::character_ai::FACS_CHANNELS` 100%.
    let amp = scale;
    for &(vid, u) in &local_coords {
        if u.z <= 0.22 {
            continue;
        }
        let front = smoothstep(0.22, 0.65, u.z);
        let left_side = smoothstep(-0.02, -0.18, u.x); // -X is Left
        let right_side = smoothstep(0.02, 0.18, u.x); // +X is Right

        // --- Brow region (y ~ 0.22..0.44) ---
        let brow_y = (-(u.y - 0.30).powi(2) / 0.016).exp();
        let brow_l = brow_y * (-(u.x + 0.30).powi(2) / 0.055).exp() * left_side * front;
        let brow_r = brow_y * (-(u.x - 0.30).powi(2) / 0.055).exp() * right_side * front;
        let brow_inner = brow_y * (-(u.x * u.x) / 0.055).exp() * front;

        if brow_l > 0.04 {
            // 0: browDownLeft
            builder.add_morph_delta(
                0,
                vid,
                Vec3::new(0.002 * brow_l * amp, -0.012 * brow_l * amp, 0.003 * brow_l * amp),
                Vec3::new(0.0, -0.18 * brow_l, 0.08 * brow_l),
            );
        }
        if brow_r > 0.04 {
            // 1: browDownRight
            builder.add_morph_delta(
                1,
                vid,
                Vec3::new(-0.002 * brow_r * amp, -0.012 * brow_r * amp, 0.003 * brow_r * amp),
                Vec3::new(0.0, -0.18 * brow_r, 0.08 * brow_r),
            );
        }
        if brow_inner > 0.04 {
            // 2: browInnerUp
            builder.add_morph_delta(
                2,
                vid,
                Vec3::new(0.0, 0.014 * brow_inner * amp, 0.002 * brow_inner * amp),
                Vec3::new(0.0, 0.20 * brow_inner, 0.05 * brow_inner),
            );
        }

        // --- Cheek squint region (y ~ -0.18..0.04) ---
        let cheek_l =
            (-(u.x + 0.44).powi(2) / 0.06 - (u.y + 0.06).powi(2) / 0.032).exp() * left_side * front;
        let cheek_r =
            (-(u.x - 0.44).powi(2) / 0.06 - (u.y + 0.06).powi(2) / 0.032).exp() * right_side * front;
        if cheek_l > 0.04 {
            // 6: cheekSquintLeft
            builder.add_morph_delta(
                6,
                vid,
                Vec3::new(-0.002 * cheek_l * amp, 0.010 * cheek_l * amp, 0.007 * cheek_l * amp),
                Vec3::new(-0.05 * cheek_l, 0.14 * cheek_l, 0.10 * cheek_l),
            );
        }
        if cheek_r > 0.04 {
            // 7: cheekSquintRight
            builder.add_morph_delta(
                7,
                vid,
                Vec3::new(0.002 * cheek_r * amp, 0.010 * cheek_r * amp, 0.007 * cheek_r * amp),
                Vec3::new(0.05 * cheek_r, 0.14 * cheek_r, 0.10 * cheek_r),
            );
        }

        // --- Eye region (y ~ 0.00..0.22, x ~ +-0.32) ---
        let eye_l =
            (-(u.x + 0.32).powi(2) / 0.032 - (u.y - 0.10).powi(2) / 0.020).exp() * left_side * front;
        let eye_r =
            (-(u.x - 0.32).powi(2) / 0.032 - (u.y - 0.10).powi(2) / 0.020).exp() * right_side * front;
        let upper_lid = smoothstep(0.06, 0.16, u.y);
        let lower_lid = smoothstep(0.12, 0.02, u.y);

        if eye_l > 0.04 {
            // 8: eyeBlinkLeft
            let blink_dy = (-0.011 * upper_lid + 0.004 * lower_lid) * eye_l * amp;
            builder.add_morph_delta(8, vid, Vec3::new(0.0, blink_dy, 0.002 * eye_l * amp), Vec3::new(0.0, -0.15 * eye_l, 0.0));
            // 10: eyeLookDownLeft
            builder.add_morph_delta(10, vid, Vec3::new(0.0, -0.006 * eye_l * amp, 0.001 * eye_l * amp), Vec3::new(0.0, -0.10 * eye_l, 0.0));
            // 12: eyeLookInLeft (+X toward nose)
            builder.add_morph_delta(12, vid, Vec3::new(0.006 * eye_l * amp, 0.0, 0.0), Vec3::new(0.10 * eye_l, 0.0, 0.0));
            // 14: eyeLookOutLeft (-X away from nose)
            builder.add_morph_delta(14, vid, Vec3::new(-0.006 * eye_l * amp, 0.0, 0.0), Vec3::new(-0.10 * eye_l, 0.0, 0.0));
            // 16: eyeLookUpLeft
            builder.add_morph_delta(16, vid, Vec3::new(0.0, 0.006 * eye_l * amp, 0.001 * eye_l * amp), Vec3::new(0.0, 0.10 * eye_l, 0.0));
            // 18: eyeSquintLeft
            let squint_dy = (-0.004 * upper_lid + 0.007 * lower_lid) * eye_l * amp;
            builder.add_morph_delta(18, vid, Vec3::new(0.0, squint_dy, 0.003 * eye_l * amp), Vec3::new(0.0, 0.08 * eye_l, 0.05 * eye_l));
            // 20: eyeWideLeft
            let wide_dy = (0.009 * upper_lid - 0.004 * lower_lid) * eye_l * amp;
            builder.add_morph_delta(20, vid, Vec3::new(0.0, wide_dy, -0.002 * eye_l * amp), Vec3::new(0.0, 0.12 * eye_l, 0.0));
        }

        if eye_r > 0.04 {
            // 9: eyeBlinkRight
            let blink_dy = (-0.011 * upper_lid + 0.004 * lower_lid) * eye_r * amp;
            builder.add_morph_delta(9, vid, Vec3::new(0.0, blink_dy, 0.002 * eye_r * amp), Vec3::new(0.0, -0.15 * eye_r, 0.0));
            // 11: eyeLookDownRight
            builder.add_morph_delta(11, vid, Vec3::new(0.0, -0.006 * eye_r * amp, 0.001 * eye_r * amp), Vec3::new(0.0, -0.10 * eye_r, 0.0));
            // 13: eyeLookInRight (-X toward nose)
            builder.add_morph_delta(13, vid, Vec3::new(-0.006 * eye_r * amp, 0.0, 0.0), Vec3::new(-0.10 * eye_r, 0.0, 0.0));
            // 15: eyeLookOutRight (+X away from nose)
            builder.add_morph_delta(15, vid, Vec3::new(0.006 * eye_r * amp, 0.0, 0.0), Vec3::new(0.10 * eye_r, 0.0, 0.0));
            // 17: eyeLookUpRight
            builder.add_morph_delta(17, vid, Vec3::new(0.0, 0.006 * eye_r * amp, 0.001 * eye_r * amp), Vec3::new(0.0, 0.10 * eye_r, 0.0));
            // 19: eyeSquintRight
            let squint_dy = (-0.004 * upper_lid + 0.007 * lower_lid) * eye_r * amp;
            builder.add_morph_delta(19, vid, Vec3::new(0.0, squint_dy, 0.003 * eye_r * amp), Vec3::new(0.0, 0.08 * eye_r, 0.05 * eye_r));
            // 21: eyeWideRight
            let wide_dy = (0.009 * upper_lid - 0.004 * lower_lid) * eye_r * amp;
            builder.add_morph_delta(21, vid, Vec3::new(0.0, wide_dy, -0.002 * eye_r * amp), Vec3::new(0.0, 0.12 * eye_r, 0.0));
        }

        // --- Jaw region (y < -0.32) ---
        let jaw_mask = smoothstep(-0.30, -0.62, u.y) * smoothstep(0.25, 0.60, u.z);
        if jaw_mask > 0.04 {
            // 24: jawOpen
            builder.add_morph_delta(
                24,
                vid,
                Vec3::new(0.0, -0.026 * jaw_mask * amp, -0.009 * jaw_mask * amp),
                Vec3::new(0.0, -0.22 * jaw_mask, -0.08 * jaw_mask),
            );
        }

        // --- Mouth corners & lips (y ~ -0.44..-0.24) ---
        let mouth_corner_l =
            (-(u.x + 0.28).powi(2) / 0.036 - (u.y + 0.34).powi(2) / 0.022).exp() * left_side * front;
        let mouth_corner_r =
            (-(u.x - 0.28).powi(2) / 0.036 - (u.y + 0.34).powi(2) / 0.022).exp() * right_side * front;
        let mouth_center =
            (-(u.x * u.x) / 0.075 - (u.y + 0.34).powi(2) / 0.024).exp() * front;

        if mouth_corner_l > 0.04 {
            // 29: mouthFrownLeft
            builder.add_morph_delta(
                29,
                vid,
                Vec3::new(-0.002 * mouth_corner_l * amp, -0.011 * mouth_corner_l * amp, -0.002 * mouth_corner_l * amp),
                Vec3::new(0.0, -0.14 * mouth_corner_l, 0.0),
            );
            // 43: mouthSmileLeft
            builder.add_morph_delta(
                43,
                vid,
                Vec3::new(-0.008 * mouth_corner_l * amp, 0.012 * mouth_corner_l * amp, -0.004 * mouth_corner_l * amp),
                Vec3::new(-0.08 * mouth_corner_l, 0.16 * mouth_corner_l, 0.04 * mouth_corner_l),
            );
        }
        if mouth_corner_r > 0.04 {
            // 30: mouthFrownRight
            builder.add_morph_delta(
                30,
                vid,
                Vec3::new(0.002 * mouth_corner_r * amp, -0.011 * mouth_corner_r * amp, -0.002 * mouth_corner_r * amp),
                Vec3::new(0.0, -0.14 * mouth_corner_r, 0.0),
            );
            // 44: mouthSmileRight
            builder.add_morph_delta(
                44,
                vid,
                Vec3::new(0.008 * mouth_corner_r * amp, 0.012 * mouth_corner_r * amp, -0.004 * mouth_corner_r * amp),
                Vec3::new(0.08 * mouth_corner_r, 0.16 * mouth_corner_r, 0.04 * mouth_corner_r),
            );
        }
        if mouth_center > 0.04 {
            let inward_x = -u.x * 0.018 * mouth_center * amp;
            let open_y = if u.y < -0.34 { -0.006 } else { 0.005 } * mouth_center * amp;
            // 31: mouthFunnel
            builder.add_morph_delta(
                31,
                vid,
                Vec3::new(inward_x * 0.7, open_y, 0.015 * mouth_center * amp),
                Vec3::new(-u.x * 0.12 * mouth_center, 0.0, 0.18 * mouth_center),
            );
            // 37: mouthPucker
            builder.add_morph_delta(
                37,
                vid,
                Vec3::new(inward_x * 1.15, 0.0, 0.018 * mouth_center * amp),
                Vec3::new(-u.x * 0.18 * mouth_center, 0.0, 0.20 * mouth_center),
            );
        }
    }
}

// ============================================================================
// Archetype 1: Humanoid (Aether 22-bone, MetaHuman 24-bone, Mixamo, UE5, etc.)
// ============================================================================

/// Build an anatomically proportioned humanoid skinned mesh with sparse ARKit facial morph deltas.
///
/// Works for any humanoid skeleton (Aether 22-bone, MetaHuman 24-bone, Mixamo, UE5 Mannequin)
/// by matching canonical bone names case-insensitively and falling back to parent-child segments.
pub fn build_skinned_humanoid_mesh(
    skeleton: &Skeleton,
    dna: Option<&CharacterDna>,
) -> SkinnedMeshBlueprint {
    let mut builder = SkinnedMeshBuilder::new("skinned_humanoid", skeleton.joints.len());
    if skeleton.joints.is_empty() {
        builder.add_uv_sphere(
            Vec3::new(0.0, 0.9, 0.0),
            Vec3::splat(0.35),
            Quat::IDENTITY,
            12,
            16,
            SkinningSpec::Rigid(0),
        );
        return builder.finish();
    }

    let pos = bind_world_positions(skeleton);
    let s = skeleton_height_scale(&pos, 1.66);

    let muscle = dna
        .map(|d| sanitize_clamp(d.muscle_mass, 0.0, 1.0, 0.5))
        .unwrap_or(0.5);
    let fat = dna
        .map(|d| sanitize_clamp(d.body_fat, 0.0, 1.0, 0.25))
        .unwrap_or(0.25);
    let sh_dna = dna
        .map(|d| sanitize_clamp(d.shoulder_width, 0.0, 1.0, 0.55))
        .unwrap_or(0.55);
    let hip_dna = dna
        .map(|d| sanitize_clamp(d.hip_width, 0.0, 1.0, 0.45))
        .unwrap_or(0.45);

    let limb_s = (0.86 + muscle * 0.28 + fat * 0.22) * s;
    let chest_w = (0.86 + sh_dna * 0.28 + muscle * 0.16 + fat * 0.18) * s;
    let chest_d = (0.86 + muscle * 0.18 + fat * 0.26) * s;
    let pelvis_w = (0.86 + hip_dna * 0.28 + fat * 0.22) * s;

    // Match canonical humanoid bones across Aether, MetaHuman, Mixamo, UE5, and Unity rigs.
    let hips = find_bone(skeleton, &["hips", "pelvis", "root"])
        .or_else(|| find_bone_contains(skeleton, &["hip", "pelvis"]))
        .unwrap_or(0);
    let spine1 = find_bone(skeleton, &["spine", "spine1", "spine01"]);
    let spine2 = find_bone(skeleton, &["chest", "spine2", "spine02"]);
    let spine3 = find_bone(skeleton, &["upperchest", "spine3", "spine03"]);
    let neck = find_bone(skeleton, &["neck", "neck01", "neck1"]);
    let head = find_bone(skeleton, &["head", "headtop"]);
    let jaw = find_bone(skeleton, &["jaw"]);
    let eye_root = find_bone(skeleton, &["eyeroot", "eyel", "eyer"]);
    let weapon_socket = find_bone(skeleton, &["weaponsocket"]);

    let l_sh = find_bone(
        skeleton,
        &["leftshoulder", "claviclel", "lclavicle", "shoulderl"],
    );
    let l_ua = find_bone(
        skeleton,
        &["leftupperarm", "upperarml", "leftarm", "arml", "lupperarm"],
    );
    let l_fa = find_bone(
        skeleton,
        &["leftforearm", "lowerarml", "leftlowerarm", "forearml", "llowerarm"],
    );
    let l_ha = find_bone(skeleton, &["lefthand", "handl", "lhand"]);

    let r_sh = find_bone(
        skeleton,
        &["rightshoulder", "clavicler", "rclavicle", "shoulderr"],
    );
    let r_ua = find_bone(
        skeleton,
        &["rightupperarm", "upperarmr", "rightarm", "armr", "rupperarm"],
    );
    let r_fa = find_bone(
        skeleton,
        &["rightforearm", "lowerarmr", "rightlowerarm", "forearmr", "rlowerarm"],
    );
    let r_ha = find_bone(skeleton, &["righthand", "handr", "rhand"]);

    let l_th = find_bone(
        skeleton,
        &["leftthigh", "thighl", "leftupleg", "leftupperleg", "lthigh"],
    );
    let l_shn = find_bone(
        skeleton,
        &["leftshin", "calfl", "leftleg", "leftlowerleg", "lcalf"],
    );
    let l_ft = find_bone(skeleton, &["leftfoot", "footl", "lfoot"]);
    let l_toe = find_bone(skeleton, &["lefttoe", "toel", "lefttoebase", "balll"]);

    let r_th = find_bone(
        skeleton,
        &["rightthigh", "thighr", "rightupleg", "rightupperleg", "rthigh"],
    );
    let r_shn = find_bone(
        skeleton,
        &["rightshin", "calfr", "rightleg", "rightlowerleg", "rcalf"],
    );
    let r_ft = find_bone(skeleton, &["rightfoot", "footr", "rfoot"]);
    let r_toe = find_bone(skeleton, &["righttoe", "toer", "righttoebase", "ballr"]);

    let mut covered: HashSet<(usize, usize)> = HashSet::new();
    let mut skip_fallback: HashSet<usize> = HashSet::new();
    for i in [jaw, eye_root, weapon_socket].into_iter().flatten() {
        skip_fallback.insert(i);
    }

    // Build ordered spine chain: [hips, spine1?, spine2?, spine3?]
    let mut spine_chain = vec![hips];
    for b in [spine1, spine2, spine3].into_iter().flatten() {
        if !spine_chain.contains(&b) {
            spine_chain.push(b);
        }
    }
    let chest_top = *spine_chain.last().unwrap_or(&hips);

    // 1. Pelvis volume (below hips up to first spine joint)
    let pelvis_low = pos[hips] - Vec3::new(0.0, 0.09 * s, 0.0);
    let pelvis_high = if spine_chain.len() > 1 {
        pos[spine_chain[1]]
    } else {
        pos[hips] + Vec3::new(0.0, 0.14 * s, 0.0)
    };
    builder.add_tapered_capsule(
        pelvis_low,
        pelvis_high,
        [0.145 * pelvis_w, 0.105 * chest_d],
        [0.132 * pelvis_w, 0.098 * chest_d],
        1.08,
        6,
        16,
        true,
        SkinningSpec::Segment {
            bone_a: hips,
            bone_b: spine_chain.get(1).copied().unwrap_or(hips),
            blend_start: 0.45,
            blend_end: 0.95,
        },
    );
    if spine_chain.len() > 1 {
        covered.insert((hips, spine_chain[1]));
    }

    // 2. Torso / Spine segments up to chest_top
    for seg in 1..spine_chain.len() {
        let a = spine_chain[seg - 1];
        let b = spine_chain[seg];
        covered.insert((a, b));
        let t0 = (seg - 1) as f32 / (spine_chain.len() - 1).max(1) as f32;
        let t1 = seg as f32 / (spine_chain.len() - 1).max(1) as f32;
        // Waist tapers slightly at mid-abdomen, expands at ribcage/chest.
        let w0 = (0.128 + 0.042 * t0) * chest_w;
        let w1 = (0.128 + 0.048 * t1) * chest_w;
        let d0 = (0.096 + 0.022 * t0) * chest_d;
        let d1 = (0.096 + 0.026 * t1) * chest_d;
        builder.add_tapered_capsule(
            pos[a],
            pos[b],
            [w0, d0],
            [w1, d1],
            1.04,
            6,
            16,
            true,
            SkinningSpec::Segment {
                bone_a: a,
                bone_b: b,
                blend_start: 0.15,
                blend_end: 0.85,
            },
        );
    }

    // Upper chest & trapezius cap bridging chest_top smoothly up to neck base
    if let Some(nk) = neck {
        covered.insert((chest_top, nk));
        let chest_cap_end = pos[nk] + Vec3::new(0.0, 0.020 * s, 0.0);
        builder.add_tapered_capsule(
            pos[chest_top],
            chest_cap_end,
            [0.175 * chest_w, 0.118 * chest_d],
            [0.135 * chest_w, 0.094 * chest_d],
            1.02,
            5,
            16,
            true,
            SkinningSpec::Segment {
                bone_a: chest_top,
                bone_b: nk,
                blend_start: 0.35,
                blend_end: 0.95,
            },
        );
    }

    // 3. Neck
    if let (Some(nk), Some(hd)) = (neck, head) {
        covered.insert((nk, hd));
        let neck_start = pos[nk] - Vec3::new(0.0, 0.02 * s, 0.0);
        let neck_end = pos[hd] + Vec3::new(0.0, 0.01 * s, 0.0);
        builder.add_tapered_capsule(
            neck_start,
            neck_end,
            [0.064 * limb_s, 0.064 * limb_s],
            [0.054 * limb_s, 0.056 * limb_s],
            0.96,
            5,
            14,
            true,
            SkinningSpec::Segment {
                bone_a: nk,
                bone_b: hd,
                blend_start: 0.20,
                blend_end: 0.85,
            },
        );
    }

    // 4. Sculpted Head + 26 ARKit/FACS sparse morph channels
    let head_bone = head.or(neck).unwrap_or(chest_top);
    build_humanoid_head_and_morphs(
        &mut builder,
        head_bone,
        neck,
        jaw,
        pos[head_bone],
        s,
        dna,
    );

    // 5. Arms (Left & Right)
    let mut build_arm = |sh: Option<usize>,
                         ua: Option<usize>,
                         fa: Option<usize>,
                         ha: Option<usize>| {
        if let (Some(sh_i), Some(ua_i)) = (sh, ua) {
            covered.insert((chest_top, sh_i));
            covered.insert((sh_i, ua_i));
            // Clavicle / shoulder bridge
            builder.add_tapered_capsule(
                pos[chest_top].lerp(pos[sh_i], 0.35),
                pos[ua_i],
                [0.068 * limb_s, 0.062 * limb_s],
                [0.056 * limb_s, 0.054 * limb_s],
                1.05,
                5,
                12,
                true,
                SkinningSpec::Segment {
                    bone_a: sh_i,
                    bone_b: ua_i,
                    blend_start: 0.25,
                    blend_end: 0.85,
                },
            );
            // Deltoid cap
            builder.add_uv_sphere(
                pos[ua_i],
                Vec3::new(0.056 * limb_s, 0.058 * limb_s, 0.056 * limb_s),
                Quat::IDENTITY,
                8,
                12,
                SkinningSpec::Fixed([ua_i, sh_i, 0, 0], [0.7, 0.3, 0.0, 0.0]),
            );
        }
        if let (Some(ua_i), Some(fa_i)) = (ua, fa) {
            covered.insert((ua_i, fa_i));
            builder.add_tapered_capsule(
                pos[ua_i],
                pos[fa_i],
                [0.050 * limb_s, 0.050 * limb_s],
                [0.040 * limb_s, 0.040 * limb_s],
                1.10,
                7,
                14,
                true,
                SkinningSpec::Segment {
                    bone_a: ua_i,
                    bone_b: fa_i,
                    blend_start: 0.65,
                    blend_end: 1.0,
                },
            );
        }
        if let (Some(fa_i), Some(ha_i)) = (fa, ha) {
            covered.insert((fa_i, ha_i));
            builder.add_tapered_capsule(
                pos[fa_i],
                pos[ha_i],
                [0.041 * limb_s, 0.039 * limb_s],
                [0.029 * limb_s, 0.026 * limb_s],
                1.08,
                7,
                14,
                true,
                SkinningSpec::Segment {
                    bone_a: fa_i,
                    bone_b: ha_i,
                    blend_start: 0.70,
                    blend_end: 1.0,
                },
            );
            // Sculpted hand extending along forearm->hand direction
            let dir = (pos[ha_i] - pos[fa_i]).normalize_or_zero();
            let dir = if dir.length_squared() > 0.5 { dir } else { Vec3::NEG_Y };
            let hand_tip = pos[ha_i] + dir * (0.115 * s);
            builder.add_tapered_capsule(
                pos[ha_i],
                hand_tip,
                [0.033 * limb_s, 0.018 * limb_s],
                [0.024 * limb_s, 0.013 * limb_s],
                1.06,
                4,
                10,
                true,
                SkinningSpec::Rigid(ha_i),
            );
        }
    };
    build_arm(l_sh, l_ua, l_fa, l_ha);
    build_arm(r_sh, r_ua, r_fa, r_ha);

    // 6. Legs (Left & Right)
    let mut build_leg = |th: Option<usize>,
                         shn: Option<usize>,
                         ft: Option<usize>,
                         toe: Option<usize>| {
        if let Some(th_i) = th {
            covered.insert((hips, th_i));
        }
        if let (Some(th_i), Some(shn_i)) = (th, shn) {
            covered.insert((th_i, shn_i));
            builder.add_tapered_capsule(
                pos[th_i],
                pos[shn_i],
                [0.082 * limb_s, 0.086 * limb_s],
                [0.056 * limb_s, 0.058 * limb_s],
                1.10,
                8,
                16,
                true,
                SkinningSpec::Chain3 {
                    prev: hips,
                    mid: th_i,
                    next: shn_i,
                },
            );
        }
        if let (Some(shn_i), Some(ft_i)) = (shn, ft) {
            covered.insert((shn_i, ft_i));
            builder.add_tapered_capsule(
                pos[shn_i],
                pos[ft_i],
                [0.057 * limb_s, 0.060 * limb_s],
                [0.038 * limb_s, 0.040 * limb_s],
                1.14,
                8,
                14,
                true,
                SkinningSpec::Segment {
                    bone_a: shn_i,
                    bone_b: ft_i,
                    blend_start: 0.72,
                    blend_end: 1.0,
                },
            );
        }
        if let Some(ft_i) = ft {
            if let Some(toe_i) = toe {
                covered.insert((ft_i, toe_i));
                // Foot arch + heel to toe
                let heel = pos[ft_i] + Vec3::new(0.0, -0.025 * s, -0.04 * s);
                let toe_tip = pos[toe_i] + Vec3::new(0.0, 0.0, 0.065 * s);
                builder.add_tapered_capsule(
                    heel,
                    toe_tip,
                    [0.044 * limb_s, 0.034 * limb_s],
                    [0.036 * limb_s, 0.022 * limb_s],
                    1.05,
                    5,
                    12,
                    true,
                    SkinningSpec::Segment {
                        bone_a: ft_i,
                        bone_b: toe_i,
                        blend_start: 0.45,
                        blend_end: 0.85,
                    },
                );
            } else {
                let foot_center = pos[ft_i] + Vec3::new(0.0, -0.02 * s, 0.06 * s);
                builder.add_bevelled_box(
                    foot_center,
                    Vec3::new(0.046 * limb_s, 0.030 * s, 0.10 * s),
                    Quat::IDENTITY,
                    0.35,
                    3,
                    SkinningSpec::Rigid(ft_i),
                );
            }
        }
    };
    build_leg(l_th, l_shn, l_ft, l_toe);
    build_leg(r_th, r_shn, r_ft, r_toe);

    // Fallback for any custom/extra bones not covered above.
    add_fallback_uncovered_bones(&mut builder, skeleton, &pos, &covered, &skip_fallback, 0.032 * s);

    builder.finish()
}

// ============================================================================
// Archetype 2: Quadruped Creature (18-bone or generic quadruped)
// ============================================================================

/// Build a muscular quadruped creature skinned mesh with snouted head, hinged jaw (`jawOpen` morph),
/// 3-segment tapered tail, and 4 articulated legs + paws.
pub fn build_skinned_quadruped_mesh(skeleton: &Skeleton) -> SkinnedMeshBlueprint {
    let mut builder = SkinnedMeshBuilder::new("skinned_quadruped", skeleton.joints.len());
    if skeleton.joints.is_empty() {
        builder.add_uv_sphere(
            Vec3::new(0.0, 0.6, 0.0),
            Vec3::new(0.25, 0.22, 0.45),
            Quat::IDENTITY,
            12,
            16,
            SkinningSpec::Rigid(0),
        );
        return builder.finish();
    }

    let pos = bind_world_positions(skeleton);
    let s = skeleton_height_scale(&pos, 1.05);

    let pelvis = find_bone(skeleton, &["pelvis", "hips", "root"]).unwrap_or(0);
    let spine1 = find_bone(skeleton, &["spine1", "spine01", "spine"]);
    let spine2 = find_bone(skeleton, &["spine2", "spine02"]);
    let spine3 = find_bone(skeleton, &["spine3", "spine03", "chest"]);
    let neck = find_bone(skeleton, &["neck", "neck1"]);
    let head = find_bone(skeleton, &["head"]);
    let jaw = find_bone(skeleton, &["jaw"]);
    let tail1 = find_bone(skeleton, &["tail1", "tail01", "tail"]);
    let tail2 = find_bone(skeleton, &["tail2", "tail02"]);
    let tail3 = find_bone(skeleton, &["tail3", "tail03"]);

    let fl_u = find_bone(skeleton, &["frontleftupper", "leftfrontupper"]);
    let fl_l = find_bone(skeleton, &["frontleftlower", "leftfrontlower"]);
    let fr_u = find_bone(skeleton, &["frontrightupper", "rightfrontupper"]);
    let fr_l = find_bone(skeleton, &["frontrightlower", "rightfrontlower"]);
    let bl_u = find_bone(skeleton, &["backleftupper", "leftbackupper"]);
    let bl_l = find_bone(skeleton, &["backleftlower", "leftbacklower"]);
    let br_u = find_bone(skeleton, &["backrightupper", "rightbackupper"]);
    let br_l = find_bone(skeleton, &["backrightlower", "rightbacklower"]);

    let mut covered: HashSet<(usize, usize)> = HashSet::new();

    // 1. Muscular quadruped torso: Pelvis -> Spine1 -> Spine2 -> Spine3
    let mut spine_chain = vec![pelvis];
    for b in [spine1, spine2, spine3].into_iter().flatten() {
        if !spine_chain.contains(&b) {
            spine_chain.push(b);
        }
    }
    let torso_radii: [([f32; 2], [f32; 2]); 3] = [
        ([0.165 * s, 0.175 * s], [0.145 * s, 0.155 * s]), // Pelvis -> Spine1 (hindquarters)
        ([0.145 * s, 0.155 * s], [0.165 * s, 0.190 * s]), // Spine1 -> Spine2 (ribcage)
        ([0.165 * s, 0.190 * s], [0.175 * s, 0.205 * s]), // Spine2 -> Spine3 (broad chest)
    ];
    for seg in 1..spine_chain.len() {
        let a = spine_chain[seg - 1];
        let b = spine_chain[seg];
        covered.insert((a, b));
        let (r0, r1) = torso_radii[(seg - 1).min(torso_radii.len() - 1)];
        builder.add_tapered_capsule(
            pos[a],
            pos[b],
            r0,
            r1,
            1.08,
            7,
            16,
            true,
            SkinningSpec::Segment {
                bone_a: a,
                bone_b: b,
                blend_start: 0.15,
                blend_end: 0.85,
            },
        );
    }

    let chest_bone = *spine_chain.last().unwrap_or(&pelvis);

    // 2. Neck
    if let Some(nk) = neck {
        covered.insert((chest_bone, nk));
        builder.add_tapered_capsule(
            pos[chest_bone],
            pos[nk],
            [0.125 * s, 0.140 * s],
            [0.095 * s, 0.105 * s],
            1.04,
            6,
            14,
            true,
            SkinningSpec::Segment {
                bone_a: chest_bone,
                bone_b: nk,
                blend_start: 0.15,
                blend_end: 0.85,
            },
        );
        if let Some(hd) = head {
            covered.insert((nk, hd));
            builder.add_tapered_capsule(
                pos[nk],
                pos[hd],
                [0.095 * s, 0.102 * s],
                [0.088 * s, 0.092 * s],
                1.02,
                5,
                14,
                true,
                SkinningSpec::Segment {
                    bone_a: nk,
                    bone_b: hd,
                    blend_start: 0.20,
                    blend_end: 0.85,
                },
            );
        }
    }

    // 3. Snouted Head + Ears + Hinged Jaw (with channel 24 `jawOpen` morph deltas)
    let head_b = head.or(neck).unwrap_or(chest_bone);
    let hp = pos[head_b];
    // Cranium
    builder.add_uv_sphere(
        hp + Vec3::new(0.0, 0.02 * s, 0.02 * s),
        Vec3::new(0.105 * s, 0.098 * s, 0.125 * s),
        Quat::IDENTITY,
        12,
        16,
        SkinningSpec::Rigid(head_b),
    );
    // Upper snout
    builder.add_tapered_capsule(
        hp + Vec3::new(0.0, 0.01 * s, 0.07 * s),
        hp + Vec3::new(0.0, -0.015 * s, 0.25 * s),
        [0.072 * s, 0.056 * s],
        [0.044 * s, 0.036 * s],
        1.02,
        5,
        12,
        true,
        SkinningSpec::Rigid(head_b),
    );
    // Pointed ears
    for side in [-1.0f32, 1.0f32] {
        let ear_base = hp + Vec3::new(side * 0.075 * s, 0.085 * s, -0.01 * s);
        let ear_tip = ear_base + Vec3::new(side * 0.035 * s, 0.105 * s, 0.015 * s);
        builder.add_tapered_capsule(
            ear_base,
            ear_tip,
            [0.028 * s, 0.016 * s],
            [0.008 * s, 0.006 * s],
            1.0,
            4,
            8,
            true,
            SkinningSpec::Rigid(head_b),
        );
    }
    // Hinged lower jaw + `jawOpen` (channel 24) morph deltas
    let jaw_b = jaw.unwrap_or(head_b);
    if let Some(j_idx) = jaw {
        covered.insert((head_b, j_idx));
    }
    let jaw_center = if jaw.is_some() {
        pos[jaw_b] + Vec3::new(0.0, -0.01 * s, 0.03 * s)
    } else {
        hp + Vec3::new(0.0, -0.065 * s, 0.14 * s)
    };
    let (jaw_v0, jaw_v1) = builder.add_uv_sphere(
        jaw_center,
        Vec3::new(0.056 * s, 0.034 * s, 0.095 * s),
        Quat::IDENTITY,
        10,
        14,
        SkinningSpec::Segment {
            bone_a: jaw_b,
            bone_b: head_b,
            blend_start: 0.75,
            blend_end: 1.0,
        },
    );
    let jaw_pivot = hp + Vec3::new(0.0, -0.03 * s, 0.04 * s);
    for vid in jaw_v0..jaw_v1 {
        let vp = Vec3::from_array(builder.positions[vid as usize]);
        let lever = ((vp.z - jaw_pivot.z) / (0.20 * s)).clamp(0.15, 1.2);
        let pd = Vec3::new(0.0, -0.075 * lever * s, -0.022 * lever * s);
        let nd = Vec3::new(0.0, -0.25 * lever, -0.08 * lever);
        builder.add_morph_delta(24, vid, pd, nd);
    }

    // 4. 3-segment tapered tail
    let mut tail_chain = vec![pelvis];
    for t in [tail1, tail2, tail3].into_iter().flatten() {
        tail_chain.push(t);
    }
    for seg in 1..tail_chain.len() {
        let a = tail_chain[seg - 1];
        let b = tail_chain[seg];
        covered.insert((a, b));
        let r0 = (0.048 - (seg as f32 - 1.0) * 0.011).max(0.016) * s;
        let r1 = (r0 * 0.72).max(0.012 * s);
        builder.add_tapered_capsule(
            pos[a],
            pos[b],
            [r0, r0],
            [r1, r1],
            1.02,
            5,
            10,
            true,
            SkinningSpec::Segment {
                bone_a: a,
                bone_b: b,
                blend_start: 0.20,
                blend_end: 0.85,
            },
        );
    }
    if let Some(&last_tail) = tail_chain.last() {
        if last_tail != pelvis {
            let prev = tail_chain[tail_chain.len() - 2];
            let dir = (pos[last_tail] - pos[prev]).normalize_or_zero();
            let dir = if dir.length_squared() > 0.5 { dir } else { Vec3::NEG_Z };
            builder.add_tapered_capsule(
                pos[last_tail],
                pos[last_tail] + dir * (0.14 * s),
                [0.022 * s, 0.022 * s],
                [0.008 * s, 0.008 * s],
                1.0,
                4,
                8,
                true,
                SkinningSpec::Rigid(last_tail),
            );
        }
    }

    // 5. 4 articulated legs + paws
    let legs = [
        (chest_bone, fl_u, fl_l),
        (chest_bone, fr_u, fr_l),
        (pelvis, bl_u, bl_l),
        (pelvis, br_u, br_l),
    ];
    for (root_b, upper_opt, lower_opt) in legs {
        if let Some(u_i) = upper_opt {
            covered.insert((root_b, u_i));
            // Shoulder / haunch muscle cap
            builder.add_uv_sphere(
                pos[u_i],
                Vec3::new(0.078 * s, 0.095 * s, 0.088 * s),
                Quat::IDENTITY,
                8,
                12,
                SkinningSpec::Fixed([u_i, root_b, 0, 0], [0.65, 0.35, 0.0, 0.0]),
            );
            if let Some(l_i) = lower_opt {
                covered.insert((u_i, l_i));
                // Upper leg
                builder.add_tapered_capsule(
                    pos[u_i],
                    pos[l_i],
                    [0.068 * s, 0.074 * s],
                    [0.044 * s, 0.046 * s],
                    1.08,
                    6,
                    12,
                    true,
                    SkinningSpec::Segment {
                        bone_a: u_i,
                        bone_b: l_i,
                        blend_start: 0.65,
                        blend_end: 1.0,
                    },
                );
                // Lower leg down to paw
                let paw_pos = Vec3::new(pos[l_i].x, (pos[l_i].y - 0.30 * s).max(0.04 * s), pos[l_i].z + 0.02 * s);
                builder.add_tapered_capsule(
                    pos[l_i],
                    paw_pos,
                    [0.042 * s, 0.044 * s],
                    [0.032 * s, 0.034 * s],
                    1.04,
                    6,
                    12,
                    true,
                    SkinningSpec::Rigid(l_i),
                );
                // Rounded paw pad
                builder.add_uv_sphere(
                    paw_pos + Vec3::new(0.0, -0.01 * s, 0.035 * s),
                    Vec3::new(0.048 * s, 0.028 * s, 0.065 * s),
                    Quat::IDENTITY,
                    8,
                    12,
                    SkinningSpec::Rigid(l_i),
                );
            }
        }
    }

    add_fallback_uncovered_bones(&mut builder, skeleton, &pos, &covered, &HashSet::new(), 0.035 * s);
    builder.finish()
}

// ============================================================================
// Archetype 3: Heavy Armored Bipedal Mech (14-bone or generic mech)
// ============================================================================

/// Build a heavy armored bipedal mech skinned mesh with bevelled armor plates, turret canopy,
/// dual autocannon pods, rear thruster pack, and reverse-joint hydraulic legs.
pub fn build_skinned_mech_mesh(skeleton: &Skeleton) -> SkinnedMeshBlueprint {
    let mut builder = SkinnedMeshBuilder::new("skinned_mech", skeleton.joints.len());
    if skeleton.joints.is_empty() {
        builder.add_bevelled_box(
            Vec3::new(0.0, 1.5, 0.0),
            Vec3::new(0.5, 0.6, 0.4),
            Quat::IDENTITY,
            0.15,
            3,
            SkinningSpec::Rigid(0),
        );
        return builder.finish();
    }

    let pos = bind_world_positions(skeleton);
    let s = skeleton_height_scale(&pos, 2.85);

    let pelvis = find_bone(skeleton, &["pelvis", "hips", "root"]).unwrap_or(0);
    let torso = find_bone(skeleton, &["torso", "chest", "spine"]);
    let turret = find_bone(skeleton, &["turret", "head", "cockpit"]);
    let l_cannon = find_bone(skeleton, &["leftcannon", "lcannon"]);
    let r_cannon = find_bone(skeleton, &["rightcannon", "rcannon"]);
    let thruster = find_bone(skeleton, &["thrusterpack", "thruster", "jetpack"]);

    let l_hip = find_bone(skeleton, &["lefthip", "lhip"]);
    let l_knee = find_bone(skeleton, &["leftknee", "lknee"]);
    let l_ankle = find_bone(skeleton, &["leftankle", "lankle"]);
    let l_foot = find_bone(skeleton, &["leftfoot", "lfoot"]);

    let r_hip = find_bone(skeleton, &["righthip", "rhip"]);
    let r_knee = find_bone(skeleton, &["rightknee", "rknee"]);
    let r_ankle = find_bone(skeleton, &["rightankle", "rankle"]);
    let r_foot = find_bone(skeleton, &["rightfoot", "rfoot"]);

    let mut covered: HashSet<(usize, usize)> = HashSet::new();

    // 1. Heavy armored pelvis block
    builder.add_bevelled_box(
        pos[pelvis],
        Vec3::new(0.46 * s, 0.22 * s, 0.34 * s),
        Quat::IDENTITY,
        0.18,
        3,
        SkinningSpec::Rigid(pelvis),
    );

    // 2. Waist hydraulic column + bevelled armored torso
    let torso_b = torso.unwrap_or(pelvis);
    if let Some(t_i) = torso {
        covered.insert((pelvis, t_i));
        builder.add_tapered_capsule(
            pos[pelvis] + Vec3::new(0.0, 0.12 * s, 0.0),
            pos[t_i],
            [0.24 * s, 0.22 * s],
            [0.28 * s, 0.25 * s],
            1.0,
            4,
            12,
            false,
            SkinningSpec::Segment {
                bone_a: pelvis,
                bone_b: t_i,
                blend_start: 0.25,
                blend_end: 0.75,
            },
        );
        builder.add_bevelled_box(
            pos[t_i] + Vec3::new(0.0, 0.18 * s, 0.02 * s),
            Vec3::new(0.56 * s, 0.36 * s, 0.42 * s),
            Quat::IDENTITY,
            0.16,
            3,
            SkinningSpec::Segment {
                bone_a: pelvis,
                bone_b: t_i,
                blend_start: 0.0,
                blend_end: 0.30,
            },
        );
    }

    // 3. Armored turret canopy + sensor visor
    let turret_b = turret.unwrap_or(torso_b);
    if let Some(tu_i) = turret {
        covered.insert((torso_b, tu_i));
        builder.add_bevelled_box(
            pos[tu_i] + Vec3::new(0.0, 0.10 * s, 0.06 * s),
            Vec3::new(0.48 * s, 0.28 * s, 0.44 * s),
            Quat::IDENTITY,
            0.22,
            3,
            SkinningSpec::Rigid(tu_i),
        );
        // Forward armored cockpit visor
        builder.add_bevelled_box(
            pos[tu_i] + Vec3::new(0.0, 0.08 * s, 0.46 * s),
            Vec3::new(0.30 * s, 0.14 * s, 0.12 * s),
            Quat::IDENTITY,
            0.25,
            2,
            SkinningSpec::Rigid(tu_i),
        );
    }

    // 4. Dual autocannon pods + twin barrels
    for c_i in [l_cannon, r_cannon].into_iter().flatten() {
        covered.insert((turret_b, c_i));
        // Weapon mount arm
        builder.add_tapered_capsule(
            pos[turret_b].lerp(pos[c_i], 0.35),
            pos[c_i],
            [0.10 * s, 0.10 * s],
            [0.09 * s, 0.09 * s],
            1.0,
            4,
            10,
            true,
            SkinningSpec::Segment {
                bone_a: turret_b,
                bone_b: c_i,
                blend_start: 0.30,
                blend_end: 0.70,
            },
        );
        // Armored weapon pod
        builder.add_bevelled_box(
            pos[c_i],
            Vec3::new(0.16 * s, 0.18 * s, 0.36 * s),
            Quat::IDENTITY,
            0.18,
            3,
            SkinningSpec::Rigid(c_i),
        );
        // Twin autocannon barrels extending forward (+Z)
        for y_off in [-0.055 * s, 0.055 * s] {
            let b0 = pos[c_i] + Vec3::new(0.0, y_off, 0.30 * s);
            let b1 = pos[c_i] + Vec3::new(0.0, y_off, 0.96 * s);
            builder.add_tapered_capsule(
                b0,
                b1,
                [0.042 * s, 0.042 * s],
                [0.036 * s, 0.036 * s],
                1.0,
                4,
                10,
                true,
                SkinningSpec::Rigid(c_i),
            );
        }
    }

    // 5. Rear thruster pack + dual exhaust nozzles
    if let Some(th_i) = thruster {
        covered.insert((torso_b, th_i));
        builder.add_bevelled_box(
            pos[th_i],
            Vec3::new(0.38 * s, 0.34 * s, 0.22 * s),
            Quat::IDENTITY,
            0.18,
            3,
            SkinningSpec::Rigid(th_i),
        );
        for side in [-1.0f32, 1.0f32] {
            let n0 = pos[th_i] + Vec3::new(side * 0.20 * s, -0.20 * s, -0.06 * s);
            let n1 = n0 + Vec3::new(0.0, -0.26 * s, -0.14 * s);
            builder.add_tapered_capsule(
                n0,
                n1,
                [0.10 * s, 0.10 * s],
                [0.14 * s, 0.14 * s],
                1.0,
                4,
                12,
                true,
                SkinningSpec::Rigid(th_i),
            );
        }
    }

    // 6. Reverse-joint hydraulic legs
    let leg_sets = [
        (l_hip, l_knee, l_ankle, l_foot),
        (r_hip, r_knee, r_ankle, r_foot),
    ];
    for (hip_o, knee_o, ankle_o, foot_o) in leg_sets {
        if let Some(h_i) = hip_o {
            covered.insert((pelvis, h_i));
            // Armored hip actuator drum
            builder.add_bevelled_box(
                pos[h_i],
                Vec3::new(0.18 * s, 0.18 * s, 0.20 * s),
                Quat::IDENTITY,
                0.22,
                3,
                SkinningSpec::Fixed([h_i, pelvis, 0, 0], [0.75, 0.25, 0.0, 0.0]),
            );
            if let Some(k_i) = knee_o {
                covered.insert((h_i, k_i));
                // Upper reverse-joint thigh strut
                builder.add_tapered_capsule(
                    pos[h_i],
                    pos[k_i],
                    [0.16 * s, 0.18 * s],
                    [0.13 * s, 0.15 * s],
                    1.04,
                    6,
                    12,
                    true,
                    SkinningSpec::Segment {
                        bone_a: h_i,
                        bone_b: k_i,
                        blend_start: 0.70,
                        blend_end: 1.0,
                    },
                );
                // Knee armor shield
                builder.add_bevelled_box(
                    pos[k_i],
                    Vec3::new(0.15 * s, 0.16 * s, 0.18 * s),
                    Quat::IDENTITY,
                    0.22,
                    2,
                    SkinningSpec::Rigid(k_i),
                );
                if let Some(a_i) = ankle_o {
                    covered.insert((k_i, a_i));
                    // Lower hydraulic shin strut
                    builder.add_tapered_capsule(
                        pos[k_i],
                        pos[a_i],
                        [0.13 * s, 0.15 * s],
                        [0.10 * s, 0.11 * s],
                        1.02,
                        6,
                        12,
                        true,
                        SkinningSpec::Segment {
                            bone_a: k_i,
                            bone_b: a_i,
                            blend_start: 0.72,
                            blend_end: 1.0,
                        },
                    );
                    if let Some(f_i) = foot_o {
                        covered.insert((a_i, f_i));
                        // Ankle piston
                        builder.add_tapered_capsule(
                            pos[a_i],
                            pos[f_i],
                            [0.10 * s, 0.11 * s],
                            [0.12 * s, 0.12 * s],
                            1.0,
                            4,
                            10,
                            true,
                            SkinningSpec::Segment {
                                bone_a: a_i,
                                bone_b: f_i,
                                blend_start: 0.55,
                                blend_end: 0.95,
                            },
                        );
                        // Wide heavy stabilizer foot + front/rear claws
                        builder.add_bevelled_box(
                            pos[f_i] + Vec3::new(0.0, -0.02 * s, 0.08 * s),
                            Vec3::new(0.24 * s, 0.08 * s, 0.34 * s),
                            Quat::IDENTITY,
                            0.20,
                            3,
                            SkinningSpec::Rigid(f_i),
                        );
                    }
                }
            }
        }
    }

    add_fallback_uncovered_bones(&mut builder, skeleton, &pos, &covered, &HashSet::new(), 0.09 * s);
    builder.finish()
}

// ============================================================================
// Archetype 4: First-Person Tactical Arms & Stylized Rifle (12-bone FPS rig)
// ============================================================================

/// Build first-person tactical forearms, gloved hands, and a stylized rifle chassis
/// weighted to `WeaponRoot`, `WeaponMag`, `WeaponBolt`, `WeaponTrigger`, `Muzzle`, and arm bones.
pub fn build_skinned_fps_arms_mesh(skeleton: &Skeleton) -> SkinnedMeshBlueprint {
    let mut builder = SkinnedMeshBuilder::new("skinned_fps_arms_weapon", skeleton.joints.len());
    if skeleton.joints.is_empty() {
        builder.add_bevelled_box(
            Vec3::new(0.0, 1.4, 0.4),
            Vec3::new(0.05, 0.08, 0.30),
            Quat::IDENTITY,
            0.15,
            3,
            SkinningSpec::Rigid(0),
        );
        return builder.finish();
    }

    let pos = bind_world_positions(skeleton);
    let cam = find_bone(skeleton, &["cameraroot", "root"]).unwrap_or(0);
    let l_ua = find_bone(skeleton, &["leftupperarm", "lupperarm"]);
    let l_fa = find_bone(skeleton, &["leftforearm", "lforearm"]);
    let l_ha = find_bone(skeleton, &["lefthand", "lhand"]);
    let r_ua = find_bone(skeleton, &["rightupperarm", "rupperarm"]);
    let r_fa = find_bone(skeleton, &["rightforearm", "rforearm"]);
    let r_ha = find_bone(skeleton, &["righthand", "rhand"]);

    let w_root = find_bone(skeleton, &["weaponroot", "gunroot", "rifle"]);
    let w_bolt = find_bone(skeleton, &["weaponbolt", "bolt"]);
    let w_mag = find_bone(skeleton, &["weaponmag", "magazine", "mag"]);
    let w_trig = find_bone(skeleton, &["weapontrigger", "trigger"]);
    let w_muzz = find_bone(skeleton, &["muzzle", "barreltip"]);

    let mut covered: HashSet<(usize, usize)> = HashSet::new();
    let mut skip_fallback: HashSet<usize> = HashSet::new();
    skip_fallback.insert(cam);

    // 1. Tactical arms & gloved hands
    let mut build_fps_arm = |ua: Option<usize>, fa: Option<usize>, ha: Option<usize>| {
        if let Some(ua_i) = ua {
            covered.insert((cam, ua_i));
        }
        if let (Some(ua_i), Some(fa_i)) = (ua, fa) {
            covered.insert((ua_i, fa_i));
            builder.add_tapered_capsule(
                pos[ua_i],
                pos[fa_i],
                [0.052, 0.052],
                [0.044, 0.044],
                1.08,
                6,
                14,
                true,
                SkinningSpec::Segment {
                    bone_a: ua_i,
                    bone_b: fa_i,
                    blend_start: 0.65,
                    blend_end: 1.0,
                },
            );
        }
        if let (Some(fa_i), Some(ha_i)) = (fa, ha) {
            covered.insert((fa_i, ha_i));
            // Tactical sleeved forearm
            builder.add_tapered_capsule(
                pos[fa_i],
                pos[ha_i],
                [0.044, 0.042],
                [0.032, 0.030],
                1.06,
                7,
                14,
                true,
                SkinningSpec::Segment {
                    bone_a: fa_i,
                    bone_b: ha_i,
                    blend_start: 0.72,
                    blend_end: 1.0,
                },
            );
            // Gloved hand + grip wrap
            let dir = (pos[ha_i] - pos[fa_i]).normalize_or_zero();
            let dir = if dir.length_squared() > 0.5 { dir } else { Vec3::Z };
            builder.add_bevelled_box(
                pos[ha_i] + dir * 0.045,
                Vec3::new(0.036, 0.028, 0.052),
                Quat::IDENTITY,
                0.35,
                3,
                SkinningSpec::Rigid(ha_i),
            );
        }
    };
    build_fps_arm(l_ua, l_fa, l_ha);
    build_fps_arm(r_ua, r_fa, r_ha);

    // 2. Stylized Tactical Rifle Chassis
    let wr = w_root.or(r_ha).unwrap_or(cam);
    if let Some(rh) = r_ha {
        covered.insert((rh, wr));
    }
    let wp = pos[wr];
    let muzzle_pos = w_muzz
        .map(|m| pos[m])
        .unwrap_or(wp + Vec3::new(0.0, 0.04, 0.46));
    let barrel_dir = (muzzle_pos - (wp + Vec3::new(0.0, 0.04, 0.0))).normalize_or_zero();
    let barrel_dir = if barrel_dir.length_squared() > 0.5 {
        barrel_dir
    } else {
        Vec3::Z
    };

    // Main rifle receiver (upper + lower)
    builder.add_bevelled_box(
        wp + Vec3::new(0.0, 0.025, 0.06),
        Vec3::new(0.026, 0.048, 0.145),
        Quat::IDENTITY,
        0.16,
        3,
        SkinningSpec::Rigid(wr),
    );
    // Tactical buttstock extending behind receiver
    builder.add_bevelled_box(
        wp + Vec3::new(0.0, 0.015, -0.15),
        Vec3::new(0.022, 0.044, 0.095),
        Quat::IDENTITY,
        0.18,
        2,
        SkinningSpec::Rigid(wr),
    );
    // Pistol grip
    builder.add_tapered_capsule(
        wp + Vec3::new(0.0, -0.015, -0.04),
        wp + Vec3::new(0.0, -0.115, -0.075),
        [0.019, 0.024],
        [0.017, 0.022],
        1.0,
        4,
        10,
        true,
        SkinningSpec::Rigid(wr),
    );
    // Top reflex optic / picatinny sight
    builder.add_bevelled_box(
        wp + Vec3::new(0.0, 0.092, 0.03),
        Vec3::new(0.018, 0.022, 0.055),
        Quat::IDENTITY,
        0.20,
        2,
        SkinningSpec::Rigid(wr),
    );

    // Barrel + ventilated handguard to Muzzle
    let barrel_start = wp + Vec3::new(0.0, 0.04, 0.18);
    let muzz_b = w_muzz.unwrap_or(wr);
    if let Some(m_i) = w_muzz {
        covered.insert((wr, m_i));
    }
    // Handguard
    let hg_end = barrel_start.lerp(muzzle_pos, 0.62);
    builder.add_bevelled_box(
        barrel_start.lerp(hg_end, 0.5),
        Vec3::new(0.024, 0.028, (hg_end - barrel_start).length().max(0.06) * 0.5),
        Quat::IDENTITY,
        0.22,
        2,
        SkinningSpec::Rigid(wr),
    );
    // Exposed barrel + muzzle brake
    builder.add_tapered_capsule(
        barrel_start,
        muzzle_pos,
        [0.014, 0.014],
        [0.012, 0.012],
        1.0,
        5,
        12,
        true,
        SkinningSpec::Segment {
            bone_a: wr,
            bone_b: muzz_b,
            blend_start: 0.75,
            blend_end: 1.0,
        },
    );
    builder.add_tapered_capsule(
        muzzle_pos - barrel_dir * 0.02,
        muzzle_pos + barrel_dir * 0.045,
        [0.017, 0.017],
        [0.016, 0.016],
        1.0,
        3,
        10,
        true,
        SkinningSpec::Rigid(muzz_b),
    );

    // Magazine weighted to WeaponMag
    if let Some(mag_i) = w_mag {
        covered.insert((wr, mag_i));
        builder.add_bevelled_box(
            pos[mag_i],
            Vec3::new(0.016, 0.088, 0.032),
            Quat::from_rotation_x(0.14),
            0.18,
            2,
            SkinningSpec::Rigid(mag_i),
        );
    }

    // Reciprocating bolt / charging handle weighted to WeaponBolt
    if let Some(bolt_i) = w_bolt {
        covered.insert((wr, bolt_i));
        builder.add_bevelled_box(
            pos[bolt_i] + Vec3::new(0.018, 0.0, 0.0),
            Vec3::new(0.016, 0.014, 0.042),
            Quat::IDENTITY,
            0.20,
            2,
            SkinningSpec::Rigid(bolt_i),
        );
    }

    // Trigger blade weighted to WeaponTrigger
    if let Some(trig_i) = w_trig {
        covered.insert((wr, trig_i));
        builder.add_bevelled_box(
            pos[trig_i],
            Vec3::new(0.006, 0.018, 0.010),
            Quat::IDENTITY,
            0.20,
            2,
            SkinningSpec::Rigid(trig_i),
        );
    }

    add_fallback_uncovered_bones(&mut builder, skeleton, &pos, &covered, &skip_fallback, 0.022);
    builder.finish()
}

// ============================================================================
// Synthetic Coliseum Rig Mesh Converter
// ============================================================================

/// Convert a [`crate::mixamo::SyntheticBakedMesh`] directly into a GPU-ready [`SkinnedMeshBlueprint`],
/// computing orthonormal tangents from normals/UVs, normalizing skin weights, and sanitizing all floats.
fn build_skinned_mesh_from_synthetic_rig(
    mesh: &crate::mixamo::SyntheticBakedMesh,
    max_joints: usize,
) -> Option<SkinnedMeshBlueprint> {
    let v_count = mesh.positions.len();
    if v_count == 0 || mesh.indices.len() < 3 {
        return None;
    }

    let max_idx = max_joints.max(1) - 1;
    let mut positions = Vec::with_capacity(v_count);
    let mut normals = Vec::with_capacity(v_count);
    let mut uvs = Vec::with_capacity(v_count);
    let mut joints = Vec::with_capacity(v_count);
    let mut weights = Vec::with_capacity(v_count);
    let mut bounds_min = Vec3::splat(f32::INFINITY);
    let mut bounds_max = Vec3::splat(f32::NEG_INFINITY);

    for i in 0..v_count {
        let p = sanitize_vec3(Vec3::from_array(mesh.positions[i]));
        bounds_min = bounds_min.min(p);
        bounds_max = bounds_max.max(p);
        positions.push(p.to_array());

        let raw_n = mesh
            .normals
            .get(i)
            .copied()
            .map(Vec3::from_array)
            .unwrap_or(Vec3::Y);
        let mut n = sanitize_vec3(raw_n).normalize_or_zero();
        if n.length_squared() < 0.5 {
            n = Vec3::Y;
        }
        normals.push(n.to_array());

        let raw_uv = mesh.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
        uvs.push([sanitize_f32(raw_uv[0], 0.0), sanitize_f32(raw_uv[1], 0.0)]);

        let raw_j = mesh.joints.get(i).copied().unwrap_or([0, 0, 0, 0]);
        let raw_w = mesh.weights.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 0.0]);
        let mut j_out = [0u16; 4];
        let mut w_out = [0.0f32; 4];
        let mut count = 0usize;
        for k in 0..4 {
            let w = sanitize_f32(raw_w[k], 0.0);
            if w <= 1.0e-6 {
                continue;
            }
            let j = (raw_j[k] as usize).min(max_idx) as u16;
            if let Some(pos) = (0..count).find(|&m| j_out[m] == j) {
                w_out[pos] += w;
            } else if count < 4 {
                j_out[count] = j;
                w_out[count] = w;
                count += 1;
            }
        }
        let sum: f32 = w_out.iter().sum();
        if sum > 1.0e-6 && sum.is_finite() {
            let inv = 1.0 / sum;
            for w in &mut w_out {
                *w *= inv;
            }
        } else {
            j_out = [(raw_j[0] as usize).min(max_idx) as u16, 0, 0, 0];
            w_out = [1.0, 0.0, 0.0, 0.0];
        }
        joints.push(j_out);
        weights.push(w_out);
    }

    // Filter valid triangles and accumulate UV-derived tangents
    let mut indices = Vec::with_capacity(mesh.indices.len());
    let mut tan_acc = vec![Vec3::ZERO; v_count];
    for tri in mesh.indices.as_chunks::<3>().0 {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a >= v_count || b >= v_count || c >= v_count {
            continue;
        }
        indices.push(tri[0]);
        indices.push(tri[1]);
        indices.push(tri[2]);

        let p0 = Vec3::from_array(positions[a]);
        let p1 = Vec3::from_array(positions[b]);
        let p2 = Vec3::from_array(positions[c]);
        let e1 = p1 - p0;
        let e2 = p2 - p0;
        let du1 = uvs[b][0] - uvs[a][0];
        let dv1 = uvs[b][1] - uvs[a][1];
        let du2 = uvs[c][0] - uvs[a][0];
        let dv2 = uvs[c][1] - uvs[a][1];
        let det = du1 * dv2 - du2 * dv1;
        if det.abs() > 1.0e-8 && det.is_finite() {
            let inv_det = 1.0 / det;
            let t = sanitize_vec3((e1 * dv2 - e2 * dv1) * inv_det);
            tan_acc[a] += t;
            tan_acc[b] += t;
            tan_acc[c] += t;
        }
    }
    if indices.is_empty() {
        return None;
    }

    let mut tangents = Vec::with_capacity(v_count);
    for i in 0..v_count {
        let n = Vec3::from_array(normals[i]);
        let raw_t = tan_acc[i];
        let mut t = raw_t - n * n.dot(raw_t);
        if t.length_squared() < 1.0e-8 {
            let ref_axis = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Z };
            t = ref_axis.cross(n);
        }
        t = t.normalize();
        tangents.push([t.x, t.y, t.z, 1.0]);
    }

    Some(SkinnedMeshBlueprint {
        name: "synthetic_coliseum_rig".to_string(),
        positions,
        normals,
        uvs,
        tangents,
        indices,
        joints,
        weights,
        morph_deltas: Vec::new(),
        bounds_min: bounds_min.to_array(),
        bounds_max: bounds_max.to_array(),
    })
}

// ============================================================================
// Preset Dispatcher
// ============================================================================

/// Fallible preset dispatcher that returns an explicit error instead of silently falling back
/// when `synthetic_coliseum_rig` is requested and its baked asset is missing or incompatible.
pub fn try_build_skinned_mesh_for_preset(
    preset: &str,
    skeleton: &Skeleton,
    dna: Option<&CharacterDna>,
) -> Result<SkinnedMeshBlueprint, String> {
    if preset.eq_ignore_ascii_case("synthetic_coliseum_rig") {
        let rig_path = crate::mixamo::find_synthetic_coliseum_rig_json().ok_or_else(|| {
            "missing synthetic_coliseum_rig.json (set AETHER_ASSET_ROOT or place under assets/synthetic_coliseum_rig/)"
                .to_string()
        })?;
        let rig = crate::mixamo::load_synthetic_baked_rig(&rig_path)?;
        if skeleton.joints.len() < rig.skeleton.joints.len() {
            return Err(format!(
                "skeleton joint count ({}) is smaller than synthetic_coliseum_rig.json joint count ({})",
                skeleton.joints.len(),
                rig.skeleton.joints.len()
            ));
        }
        return build_skinned_mesh_from_synthetic_rig(&rig.mesh, skeleton.joints.len().max(1))
            .ok_or_else(|| {
                "failed to build skinned mesh from synthetic_coliseum_rig.json".to_string()
            });
    }

    Ok(build_skinned_mesh_for_preset(preset, skeleton, dna))
}

/// Dispatch to the matching archetype skinned mesh builder by `preset` name or inferred skeleton joints.
pub fn build_skinned_mesh_for_preset(
    preset: &str,
    skeleton: &Skeleton,
    dna: Option<&CharacterDna>,
) -> SkinnedMeshBlueprint {
    if preset.eq_ignore_ascii_case("synthetic_coliseum_rig") {
        if let Some(rig_path) = crate::mixamo::find_synthetic_coliseum_rig_json() {
            if let Ok(rig) = crate::mixamo::load_synthetic_baked_rig(&rig_path) {
                if skeleton.joints.len() >= rig.skeleton.joints.len() {
                    let max_joints = skeleton.joints.len().max(1);
                    if let Some(bp) = build_skinned_mesh_from_synthetic_rig(&rig.mesh, max_joints) {
                        return bp;
                    }
                }
            }
        }
        return build_skinned_humanoid_mesh(skeleton, dna);
    }

    let key = preset.trim().to_ascii_lowercase();
    if key == "quadruped_creature" || key.contains("quadruped") || key.contains("creature") {
        return build_skinned_quadruped_mesh(skeleton);
    }
    if key == "mech_biped" || key.contains("mech") {
        return build_skinned_mech_mesh(skeleton);
    }
    if key == "fps_arms_weapon" || key.contains("fps") || key.contains("weapon") {
        return build_skinned_fps_arms_mesh(skeleton);
    }
    if matches!(
        key.as_str(),
        "biped_shooter" | "action_rpg_hero" | "open_world_survival"
    ) || key.contains("humanoid")
        || key.contains("biped")
        || key.contains("metahuman")
    {
        return build_skinned_humanoid_mesh(skeleton, dna);
    }

    // Fallback: infer archetype from skeleton bone names.
    if find_bone(skeleton, &["weaponroot", "weaponmag", "cameraroot"]).is_some() {
        build_skinned_fps_arms_mesh(skeleton)
    } else if find_bone(skeleton, &["turret", "thrusterpack", "leftcannon"]).is_some() {
        build_skinned_mech_mesh(skeleton)
    } else if find_bone(skeleton, &["tail1", "frontleftupper", "backleftupper"]).is_some() {
        build_skinned_quadruped_mesh(skeleton)
    } else {
        build_skinned_humanoid_mesh(skeleton, dna)
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim_editor::{AnimEditorState, VALID_PRESETS};

    fn assert_valid_skinned_blueprint(bp: &SkinnedMeshBlueprint, skeleton: &Skeleton) {
        let v_count = bp.positions.len();
        assert!(v_count > 0, "{}: expected non-empty vertices", bp.name);
        assert_eq!(bp.normals.len(), v_count, "{}: normals length mismatch", bp.name);
        assert_eq!(bp.uvs.len(), v_count, "{}: uvs length mismatch", bp.name);
        assert_eq!(bp.tangents.len(), v_count, "{}: tangents length mismatch", bp.name);
        assert_eq!(bp.joints.len(), v_count, "{}: joints length mismatch", bp.name);
        assert_eq!(bp.weights.len(), v_count, "{}: weights length mismatch", bp.name);

        assert!(!bp.indices.is_empty(), "{}: expected non-empty indices", bp.name);
        assert_eq!(bp.indices.len() % 3, 0, "{}: indices must be triangles", bp.name);
        for &idx in &bp.indices {
            assert!(
                (idx as usize) < v_count,
                "{}: triangle index {} out of range {}",
                bp.name,
                idx,
                v_count
            );
        }

        let max_joints = skeleton.joints.len().max(1);
        for i in 0..v_count {
            let p = bp.positions[i];
            let n = bp.normals[i];
            let uv = bp.uvs[i];
            let t = bp.tangents[i];
            let j = bp.joints[i];
            let w = bp.weights[i];

            assert!(p.iter().all(|v| v.is_finite()), "{}: non-finite pos at {}", bp.name, i);
            assert!(n.iter().all(|v| v.is_finite()), "{}: non-finite normal at {}", bp.name, i);
            let n_len = Vec3::from_array(n).length();
            assert!(
                (n_len - 1.0).abs() < 1.0e-3,
                "{}: non-unit normal len={} at {}",
                bp.name,
                n_len,
                i
            );
            assert!(uv.iter().all(|v| v.is_finite()), "{}: non-finite uv at {}", bp.name, i);
            assert!(t.iter().all(|v| v.is_finite()), "{}: non-finite tangent at {}", bp.name, i);
            let t_vec = Vec3::new(t[0], t[1], t[2]);
            assert!(
                (t_vec.length() - 1.0).abs() < 1.0e-3,
                "{}: non-unit tangent at {}",
                bp.name,
                i
            );
            assert!(
                t_vec.dot(Vec3::from_array(n)).abs() < 1.0e-2,
                "{}: tangent not orthogonal to normal at {}",
                bp.name,
                i
            );
            assert_eq!(t[3], 1.0, "{}: tangent handedness must be 1.0", bp.name);

            for k in 0..4 {
                assert!(
                    (j[k] as usize) < max_joints,
                    "{}: joint {} >= {} at vert {}",
                    bp.name,
                    j[k],
                    max_joints,
                    i
                );
                assert!(
                    w[k].is_finite() && w[k] >= 0.0,
                    "{}: invalid weight {} at vert {}",
                    bp.name,
                    w[k],
                    i
                );
            }
            let w_sum: f32 = w.iter().sum();
            assert!(
                (w_sum - 1.0).abs() < 1.0e-3,
                "{}: weight sum {} != 1.0 at vert {}",
                bp.name,
                w_sum,
                i
            );
        }

        // Bounds check
        for axis in 0..3 {
            assert!(bp.bounds_min[axis].is_finite() && bp.bounds_max[axis].is_finite());
            assert!(bp.bounds_min[axis] <= bp.bounds_max[axis]);
        }
        for d in &bp.morph_deltas {
            assert!(d.channel < 52, "{}: morph channel {} >= 52", bp.name, d.channel);
            assert!(
                (d.vertex_index as usize) < v_count,
                "{}: morph vertex {} >= {}",
                bp.name,
                d.vertex_index,
                v_count
            );
            assert!(d.pos_delta.iter().all(|v| v.is_finite()));
            assert!(d.normal_delta.iter().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn all_six_presets_generate_valid_skinned_meshes() {
        for &preset in &VALID_PRESETS {
            let mut editor = AnimEditorState::new();
            editor
                .load_preset(preset)
                .unwrap_or_else(|e| panic!("failed to load preset {preset}: {e}"));
            let bp = build_skinned_mesh_for_preset(preset, &editor.skeleton, None);
            assert_valid_skinned_blueprint(&bp, &editor.skeleton);

            if matches!(
                preset,
                "biped_shooter" | "action_rpg_hero" | "open_world_survival"
            ) {
                assert!(
                    !bp.morph_deltas.is_empty(),
                    "humanoid preset {preset} should generate ARKit facial morph deltas"
                );
                let channels: HashSet<u16> = bp.morph_deltas.iter().map(|d| d.channel).collect();
                for &req_ch in &[
                    0, 1, 2, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 24, 29,
                    30, 31, 37, 43, 44,
                ] {
                    assert!(
                        channels.contains(&req_ch),
                        "humanoid preset {preset} missing required FACS channel {req_ch}"
                    );
                }
            } else if preset == "quadruped_creature" {
                assert!(
                    bp.morph_deltas.iter().any(|d| d.channel == 24),
                    "quadruped preset should have jawOpen (channel 24) morph deltas"
                );
            }
        }
    }

    #[test]
    fn humanoid_dna_scales_body_proportions_and_sanitizes_nans() {
        let mut editor = AnimEditorState::new();
        editor.load_preset("biped_shooter").unwrap();

        let slim_dna = CharacterDna {
            muscle_mass: 0.1,
            body_fat: 0.05,
            shoulder_width: 0.2,
            hip_width: 0.2,
            ..CharacterDna::default()
        };
        let broad_dna = CharacterDna {
            muscle_mass: 0.95,
            body_fat: 0.85,
            shoulder_width: 0.95,
            hip_width: 0.95,
            ..CharacterDna::default()
        };
        let nan_dna = CharacterDna {
            muscle_mass: f32::NAN,
            body_fat: f32::INFINITY,
            shoulder_width: f32::NEG_INFINITY,
            hip_width: f32::NAN,
            ..CharacterDna::default()
        };

        let bp_slim = build_skinned_humanoid_mesh(&editor.skeleton, Some(&slim_dna));
        let bp_broad = build_skinned_humanoid_mesh(&editor.skeleton, Some(&broad_dna));
        let bp_nan = build_skinned_humanoid_mesh(&editor.skeleton, Some(&nan_dna));

        assert_valid_skinned_blueprint(&bp_slim, &editor.skeleton);
        assert_valid_skinned_blueprint(&bp_broad, &editor.skeleton);
        assert_valid_skinned_blueprint(&bp_nan, &editor.skeleton);

        let slim_w = bp_slim.bounds_max[0] - bp_slim.bounds_min[0];
        let broad_w = bp_broad.bounds_max[0] - bp_broad.bounds_min[0];
        assert!(
            broad_w > slim_w,
            "broad DNA width ({broad_w}) should exceed slim DNA width ({slim_w})"
        );
    }

    #[test]
    fn dispatcher_infers_archetype_from_skeleton_when_preset_unknown() {
        let mut editor = AnimEditorState::new();
        editor.load_preset("mech_biped").unwrap();
        let bp_mech = build_skinned_mesh_for_preset("custom_imported", &editor.skeleton, None);
        assert_eq!(bp_mech.name, "skinned_mech");
        assert_valid_skinned_blueprint(&bp_mech, &editor.skeleton);

        editor.load_preset("fps_arms_weapon").unwrap();
        let bp_fps = build_skinned_mesh_for_preset("", &editor.skeleton, None);
        assert_eq!(bp_fps.name, "skinned_fps_arms_weapon");
        assert_valid_skinned_blueprint(&bp_fps, &editor.skeleton);
    }

    #[test]
    fn synthetic_coliseum_rig_mesh_conversion_and_preset_fallback_are_valid() {
        let mut editor = AnimEditorState::new();
        editor.load_preset("biped_shooter").unwrap();

        let baked = crate::mixamo::SyntheticBakedMesh {
            positions: vec![
                [0.0, 0.0, 0.0],
                [0.4, 0.0, 0.0],
                [0.0, 0.4, 0.0],
            ],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            indices: vec![0, 1, 2],
            joints: vec![[0, 1, 999, 0]; 3],
            weights: vec![[2.0, 2.0, f32::NAN, 0.0]; 3],
        };
        let bp = build_skinned_mesh_from_synthetic_rig(&baked, editor.skeleton.joints.len())
            .expect("valid synthetic baked mesh");
        assert_eq!(bp.name, "synthetic_coliseum_rig");
        assert_valid_skinned_blueprint(&bp, &editor.skeleton);

        let bp_preset =
            build_skinned_mesh_for_preset("synthetic_coliseum_rig", &editor.skeleton, None);
        assert_valid_skinned_blueprint(&bp_preset, &editor.skeleton);
    }

    #[test]
    fn try_build_skinned_mesh_for_preset_errors_on_incompatible_or_missing_synthetic_rig() {
        let empty_skel = Skeleton {
            joints: Vec::new(),
            inverse_bind_matrices: Vec::new(),
        };
        let err = try_build_skinned_mesh_for_preset("synthetic_coliseum_rig", &empty_skel, None)
            .expect_err("synthetic_coliseum_rig must return Err instead of silently falling back");
        assert!(!err.is_empty());

        let mut editor = AnimEditorState::new();
        editor.load_preset("biped_shooter").unwrap();
        let ok_bp = try_build_skinned_mesh_for_preset("biped_shooter", &editor.skeleton, None)
            .expect("procedural preset should succeed");
        assert_valid_skinned_blueprint(&ok_bp, &editor.skeleton);
    }
}
