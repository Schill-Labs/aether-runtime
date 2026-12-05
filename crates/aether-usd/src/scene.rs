//! Extract engine-ready meshes, materials, transforms, and skeletons from a composed USD stage.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use glam::{Mat3, Mat4, Vec2, Vec3};

use crate::compose::ComposedStage;
use crate::layer::{
    resolve_sdf_path, split_property_path, AttrSpec, Interpolation, PrimSpec, Specifier, UpAxis,
    Value,
};
use crate::xform::{
    decompose_trs, eval_local_xform, safe_inverse, usd_matrix_to_glam, usd_quat_wxyz_to_glam,
    StageBasis,
};
use crate::{
    UsdChannel, UsdClip, UsdError, UsdJoint, UsdMaterial, UsdMesh, UsdNode, UsdSample, UsdScene,
    UsdTextureRef,
};

/// Build a [`UsdScene`] from a [`ComposedStage`].
pub fn extract_scene(stage: &ComposedStage) -> Result<UsdScene, UsdError> {
    let basis = StageBasis::new(stage.up_axis, stage.meters_per_unit);
    let mut notes = stage.notes.clone();
    if stage.up_axis == UpAxis::Z {
        notes.push("usd_up_z_to_y".into());
    } else if stage.up_axis == UpAxis::X {
        notes.push("usd_up_x_to_y".into());
    }
    if (basis.meters_per_unit - 1.0).abs() > 1e-6 {
        if (basis.meters_per_unit - 0.01).abs() < 1e-6 {
            notes.push("usd_unit_cm_to_m".into());
        } else {
            notes.push(format!("usd_unit_scale:{:.6}", basis.meters_per_unit));
        }
    }

    // Index every active non-class prim by absolute path for material/shader/skeleton lookups.
    let mut prim_index: HashMap<String, &PrimSpec> = HashMap::new();
    for root in &stage.root_prims {
        let path = format!("/{}", root.name);
        index_prims(root, &path, &mut prim_index);
    }

    // Extract UsdPreviewSurface materials.
    let mut materials = Vec::new();
    let mut material_index: HashMap<String, usize> = HashMap::new();
    let mut sorted_paths: Vec<&String> = prim_index.keys().collect();
    sorted_paths.sort();
    for path in sorted_paths {
        let prim = prim_index[path];
        if prim.type_name.as_deref() == Some("Material") {
            let mat = extract_material(path, prim, &prim_index, stage.start_time_code);
            let idx = materials.len();
            material_index.insert(path.clone(), idx);
            materials.push(mat);
        }
    }

    // Extract Skeletons and SkelAnimations.
    let (joints, clips, skel_joint_offsets) = extract_skeletons(
        &prim_index,
        &basis,
        stage.start_time_code,
        stage.time_codes_per_second,
    );

    // Traverse hierarchy to build nodes and meshes.
    let mut nodes = Vec::new();
    let mut meshes = Vec::new();
    let mut ctx = ExtractCtx {
        basis,
        eval_time: stage.start_time_code,
        prim_index: &prim_index,
        material_index: &material_index,
        skel_joint_offsets: &skel_joint_offsets,
        nodes: &mut nodes,
        meshes: &mut meshes,
        notes: &mut notes,
    };

    for root in &stage.root_prims {
        let path = format!("/{}", root.name);
        ctx.visit_prim(root, &path, None, Mat4::IDENTITY, None, None);
    }

    Ok(UsdScene {
        up_axis: stage.up_axis,
        meters_per_unit: basis.meters_per_unit,
        time_codes_per_second: stage.time_codes_per_second,
        nodes,
        meshes,
        materials,
        joints,
        clips,
        notes,
    })
}

fn index_prims<'a>(prim: &'a PrimSpec, path: &str, out: &mut HashMap<String, &'a PrimSpec>) {
    if prim.specifier == Specifier::Class || prim.active == Some(false) {
        return;
    }
    out.insert(path.to_string(), prim);
    for child in &prim.children {
        let cpath = format!("{path}/{}", child.name);
        index_prims(child, &cpath, out);
    }
}

struct ExtractCtx<'a> {
    basis: StageBasis,
    eval_time: Option<f64>,
    prim_index: &'a HashMap<String, &'a PrimSpec>,
    material_index: &'a HashMap<String, usize>,
    skel_joint_offsets: &'a HashMap<String, (usize, usize)>,
    nodes: &'a mut Vec<UsdNode>,
    meshes: &'a mut Vec<UsdMesh>,
    notes: &'a mut Vec<String>,
}

impl<'a> ExtractCtx<'a> {
    fn visit_prim(
        &mut self,
        prim: &PrimSpec,
        path: &str,
        parent_node: Option<usize>,
        parent_world: Mat4,
        inherited_material: Option<&str>,
        inherited_skeleton: Option<&str>,
    ) {
        if prim.specifier == Specifier::Class || prim.active == Some(false) {
            return;
        }
        // Skip Material / Shader / GeomSubset subtrees during scene-node traversal.
        if matches!(
            prim.type_name.as_deref(),
            Some("Material" | "Shader" | "GeomSubset" | "SkelAnimation")
        ) {
            return;
        }

        let (local, reset_stack) = eval_local_xform(prim, self.eval_time);
        let world = if reset_stack {
            local
        } else {
            parent_world * local
        };

        let bound_material =
            resolve_material_binding(prim, path).or_else(|| inherited_material.map(str::to_string));
        let bound_skeleton = resolve_skeleton_binding(prim, path, self.prim_index)
            .or_else(|| inherited_skeleton.map(str::to_string));

        let engine_local = self.basis.convert_matrix(local);
        let (t, r, s) = decompose_trs(engine_local);
        let node_idx = self.nodes.len();
        self.nodes.push(UsdNode {
            path: path.to_string(),
            name: prim.name.clone(),
            type_name: prim.type_name.clone().unwrap_or_default(),
            parent: parent_node,
            translation: t,
            rotation: r,
            scale: s,
        });

        if prim.type_name.as_deref() == Some("Mesh") {
            self.extract_mesh(
                prim,
                path,
                node_idx,
                world,
                bound_material.as_deref(),
                bound_skeleton.as_deref(),
            );
        }

        for child in &prim.children {
            let child_path = format!("{path}/{}", child.name);
            self.visit_prim(
                child,
                &child_path,
                Some(node_idx),
                world,
                bound_material.as_deref(),
                bound_skeleton.as_deref(),
            );
        }
    }

    fn extract_mesh(
        &mut self,
        prim: &PrimSpec,
        path: &str,
        node_idx: usize,
        world: Mat4,
        bound_material: Option<&str>,
        bound_skeleton: Option<&str>,
    ) {
        let Some(raw_points) = prim
            .attr("points")
            .and_then(|a| a.value_at_start(self.eval_time))
            .and_then(Value::to_vec3_f32_vec)
        else {
            return;
        };
        let Some(face_counts) = prim
            .attr("faceVertexCounts")
            .and_then(|a| a.value_at_start(self.eval_time))
            .and_then(Value::to_i32_vec)
        else {
            return;
        };
        let Some(face_indices) = prim
            .attr("faceVertexIndices")
            .and_then(|a| a.value_at_start(self.eval_time))
            .and_then(Value::to_i32_vec)
        else {
            return;
        };
        if raw_points.is_empty() || face_counts.is_empty() || face_indices.is_empty() {
            return;
        }

        let num_faces = face_counts.len();
        let total_corners: usize = face_counts
            .iter()
            .filter(|&&c| c > 0)
            .map(|&c| c as usize)
            .sum();

        // Check skinning binding (`primvars:skel:jointIndices` + `primvars:skel:jointWeights`).
        let skin_info = bound_skeleton
            .and_then(|sp| self.skel_joint_offsets.get(sp).copied())
            .and_then(|(joint_base, joint_count)| {
                extract_mesh_skinning(
                    prim,
                    self.eval_time,
                    raw_points.len(),
                    joint_base,
                    joint_count,
                )
            });

        let geom_bind = prim
            .attr("primvars:skel:geomBindTransform")
            .and_then(|a| a.value_at_start(self.eval_time))
            .and_then(Value::as_matrix4)
            .map(|m| usd_matrix_to_glam(&m))
            .unwrap_or(Mat4::IDENTITY);

        // Static meshes bake world transform + stage basis into vertices.
        // Skinned meshes bake only geomBindTransform + stage basis so joint inverse binds align.
        let stage_to_engine = self.basis.stage_to_engine();
        let mesh_xform = if skin_info.is_some() {
            stage_to_engine * geom_bind
        } else {
            stage_to_engine * world
        };
        let normal_mat = {
            let m3 = Mat3::from_mat4(mesh_xform);
            if m3.determinant().abs() > 1e-12 {
                m3.inverse().transpose()
            } else {
                Mat3::IDENTITY
            }
        };

        let left_handed = prim
            .attr("orientation")
            .and_then(|a| a.value_at_start(self.eval_time))
            .and_then(Value::as_str)
            == Some("leftHanded");
        let flip_winding = left_handed ^ (mesh_xform.determinant() < 0.0);

        let double_sided = prim
            .attr("doubleSided")
            .and_then(|a| a.value_at_start(self.eval_time))
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let transformed_points: Vec<[f32; 3]> = raw_points
            .iter()
            .map(|&p| mesh_xform.transform_point3(Vec3::from_array(p)).to_array())
            .collect();

        // Authoring order for normals: `primvars:normals` takes precedence over `normals`.
        let normal_sampler = read_vec3_sampler(
            prim,
            "primvars:normals",
            Some("primvars:normals:indices"),
            self.eval_time,
            raw_points.len(),
            num_faces,
            total_corners,
            false,
        )
        .or_else(|| {
            read_vec3_sampler(
                prim,
                "normals",
                None,
                self.eval_time,
                raw_points.len(),
                num_faces,
                total_corners,
                true,
            )
        });

        // Primary UV primvar: `primvars:st`, with common fallbacks.
        let uv_sampler = [
            ("primvars:st", "primvars:st:indices"),
            ("primvars:st0", "primvars:st0:indices"),
            ("primvars:UVMap", "primvars:UVMap:indices"),
            ("primvars:uv", "primvars:uv:indices"),
            ("primvars:map1", "primvars:map1:indices"),
        ]
        .into_iter()
        .find_map(|(val_name, idx_name)| {
            read_vec2_sampler(
                prim,
                val_name,
                Some(idx_name),
                self.eval_time,
                raw_points.len(),
                num_faces,
                total_corners,
            )
        });

        let color_sampler = read_vec3_sampler(
            prim,
            "primvars:displayColor",
            Some("primvars:displayColor:indices"),
            self.eval_time,
            raw_points.len(),
            num_faces,
            total_corners,
            false,
        );

        let opacity_sampler = read_f32_sampler(
            prim,
            "primvars:displayOpacity",
            Some("primvars:displayOpacity:indices"),
            self.eval_time,
            raw_points.len(),
            num_faces,
            total_corners,
        );

        // Assign each face to either a GeomSubset material or the Mesh's own material.
        let default_mat_idx = bound_material.and_then(|p| self.material_index.get(p).copied());
        let mut face_groups: Vec<(Option<String>, Option<usize>)> =
            vec![(None, default_mat_idx); num_faces];
        let mut has_subset_splits = false;
        for child in &prim.children {
            if child.specifier == Specifier::Class
                || child.active == Some(false)
                || child.type_name.as_deref() != Some("GeomSubset")
            {
                continue;
            }
            let elem_type = child
                .attr("elementType")
                .and_then(|a| a.value_at_start(self.eval_time))
                .and_then(Value::as_str)
                .unwrap_or("face");
            if elem_type != "face" {
                continue;
            }
            let subset_path = format!("{path}/{}", child.name);
            let Some(subset_mat_path) = resolve_material_binding(child, &subset_path) else {
                continue;
            };
            let subset_mat_idx = self.material_index.get(&subset_mat_path).copied();
            let Some(subset_faces) = child
                .attr("indices")
                .and_then(|a| a.value_at_start(self.eval_time))
                .and_then(Value::to_i32_vec)
            else {
                continue;
            };
            has_subset_splits = true;
            for f_raw in subset_faces {
                if f_raw >= 0 && (f_raw as usize) < num_faces {
                    face_groups[f_raw as usize] = (Some(child.name.clone()), subset_mat_idx);
                }
            }
        }

        // First pass: triangulate every face into corner triples `(face_idx, corner_idx, point_idx)`
        // and accumulate smooth normals per control point when normals are unauthored.
        #[derive(Clone, Copy)]
        struct CornerRef {
            face_idx: usize,
            corner_idx: usize,
            point_idx: usize,
        }

        type MaterialGroupKey = (Option<String>, Option<usize>);
        let mut group_order: Vec<MaterialGroupKey> = Vec::new();
        let mut group_tris: HashMap<MaterialGroupKey, Vec<[CornerRef; 3]>> = HashMap::new();
        let mut smooth_accum = if normal_sampler.is_none() {
            vec![Vec3::ZERO; transformed_points.len()]
        } else {
            Vec::new()
        };

        let mut corner_cursor = 0usize;
        for (face_idx, &raw_count) in face_counts.iter().enumerate() {
            if raw_count <= 0 {
                continue;
            }
            let count = raw_count as usize;
            if corner_cursor + count > face_indices.len() {
                self.notes
                    .push(format!("usd_mesh_truncated_indices:{path}:face_{face_idx}"));
                break;
            }
            let f_indices = &face_indices[corner_cursor..corner_cursor + count];
            let base_corner = corner_cursor;
            corner_cursor += count;
            if count < 3 {
                continue;
            }
            let mut valid = true;
            let mut poly_pts = Vec::with_capacity(count);
            for &pi in f_indices {
                if pi < 0 || (pi as usize) >= transformed_points.len() {
                    valid = false;
                    break;
                }
                poly_pts.push(Vec3::from_array(transformed_points[pi as usize]));
            }
            if !valid {
                continue;
            }

            let local_tris = triangulate_polygon(&poly_pts);
            let key = face_groups[face_idx].clone();
            if !group_tris.contains_key(&key) {
                group_order.push(key.clone());
            }
            let bucket = group_tris.entry(key).or_default();
            for [a, b, c] in local_tris {
                let (i0, i1, i2) = if flip_winding { (a, c, b) } else { (a, b, c) };
                let c0 = CornerRef {
                    face_idx,
                    corner_idx: base_corner + i0,
                    point_idx: f_indices[i0] as usize,
                };
                let c1 = CornerRef {
                    face_idx,
                    corner_idx: base_corner + i1,
                    point_idx: f_indices[i1] as usize,
                };
                let c2 = CornerRef {
                    face_idx,
                    corner_idx: base_corner + i2,
                    point_idx: f_indices[i2] as usize,
                };
                if !smooth_accum.is_empty() {
                    let p0 = Vec3::from_array(transformed_points[c0.point_idx]);
                    let p1 = Vec3::from_array(transformed_points[c1.point_idx]);
                    let p2 = Vec3::from_array(transformed_points[c2.point_idx]);
                    let fn_v = (p1 - p0).cross(p2 - p0);
                    smooth_accum[c0.point_idx] += fn_v;
                    smooth_accum[c1.point_idx] += fn_v;
                    smooth_accum[c2.point_idx] += fn_v;
                }
                bucket.push([c0, c1, c2]);
            }
        }

        let smooth_normals: Vec<[f32; 3]> = smooth_accum
            .into_iter()
            .map(|n| n.try_normalize().unwrap_or(Vec3::Y).to_array())
            .collect();

        // Second pass: emit one tightly indexed UsdMesh per material group.
        for key in group_order {
            let Some(tris) = group_tris.remove(&key) else {
                continue;
            };
            if tris.is_empty() {
                continue;
            }
            let (subset_name, material_index) = key;
            let mut positions = Vec::new();
            let mut normals = Vec::new();
            let mut uvs = Vec::new();
            let mut colors = Vec::new();
            let mut skin_joints = Vec::new();
            let mut skin_weights = Vec::new();
            let mut indices = Vec::with_capacity(tris.len() * 3);
            let mut has_uvs = uv_sampler.is_some();
            let has_colors = color_sampler.is_some();
            let mut opacity_sum = 0.0f64;
            let mut opacity_count = 0usize;

            #[derive(Hash, PartialEq, Eq)]
            struct VertKey {
                point_idx: usize,
                normal: [u32; 3],
                uv: [u32; 2],
                color: [u32; 3],
            }
            let mut dedup: HashMap<VertKey, u32> = HashMap::new();

            for tri in tris {
                for cref in tri {
                    let pos = transformed_points[cref.point_idx];
                    let norm = match &normal_sampler {
                        Some(sampler) => {
                            let raw_n = sampler
                                .get(cref.face_idx, cref.corner_idx, cref.point_idx)
                                .unwrap_or([0.0, 1.0, 0.0]);
                            (normal_mat * Vec3::from_array(raw_n))
                                .try_normalize()
                                .unwrap_or(Vec3::Y)
                                .to_array()
                        }
                        None => smooth_normals[cref.point_idx],
                    };
                    let uv = match &uv_sampler {
                        Some(sampler) => sampler
                            .get(cref.face_idx, cref.corner_idx, cref.point_idx)
                            .unwrap_or([0.0, 0.0]),
                        None => [0.0, 0.0],
                    };
                    let color = match &color_sampler {
                        Some(sampler) => sampler
                            .get(cref.face_idx, cref.corner_idx, cref.point_idx)
                            .unwrap_or([1.0, 1.0, 1.0]),
                        None => [1.0, 1.0, 1.0],
                    };
                    if let Some(op_s) = &opacity_sampler {
                        if let Some(op) = op_s.get(cref.face_idx, cref.corner_idx, cref.point_idx) {
                            opacity_sum += f64::from(op);
                            opacity_count += 1;
                        }
                    }

                    let vkey = VertKey {
                        point_idx: cref.point_idx,
                        normal: [norm[0].to_bits(), norm[1].to_bits(), norm[2].to_bits()],
                        uv: [uv[0].to_bits(), uv[1].to_bits()],
                        color: [color[0].to_bits(), color[1].to_bits(), color[2].to_bits()],
                    };
                    let idx = if let Some(&existing) = dedup.get(&vkey) {
                        existing
                    } else {
                        let new_idx = positions.len() as u32;
                        dedup.insert(vkey, new_idx);
                        positions.push(pos);
                        normals.push(norm);
                        if has_uvs {
                            uvs.push(uv);
                        }
                        if has_colors {
                            colors.push(color);
                        }
                        if let Some((ref sj, ref sw)) = skin_info {
                            skin_joints.push(sj[cref.point_idx]);
                            skin_weights.push(sw[cref.point_idx]);
                        }
                        new_idx
                    };
                    indices.push(idx);
                }
            }

            if !has_uvs {
                has_uvs = false;
            }
            let display_color = if !colors.is_empty() {
                let mut sum = [0.0f64; 3];
                for c in &colors {
                    sum[0] += f64::from(c[0]);
                    sum[1] += f64::from(c[1]);
                    sum[2] += f64::from(c[2]);
                }
                let n = colors.len() as f64;
                Some([
                    (sum[0] / n).clamp(0.0, 1.0) as f32,
                    (sum[1] / n).clamp(0.0, 1.0) as f32,
                    (sum[2] / n).clamp(0.0, 1.0) as f32,
                ])
            } else {
                None
            };
            let display_opacity = if opacity_count > 0 {
                Some((opacity_sum / opacity_count as f64).clamp(0.0, 1.0) as f32)
            } else {
                None
            };

            let part_name = match (&subset_name, has_subset_splits) {
                (Some(sub), _) => format!("{}_{}", prim.name, sub),
                (None, true) => format!("{}_default", prim.name),
                (None, false) => prim.name.clone(),
            };

            self.meshes.push(UsdMesh {
                path: path.to_string(),
                name: part_name,
                mesh_name: prim.name.clone(),
                subset_name,
                node_index: node_idx,
                material_index,
                double_sided,
                positions,
                normals,
                uvs: if has_uvs { uvs } else { Vec::new() },
                colors,
                display_color,
                display_opacity,
                indices,
                skin_joints,
                skin_weights,
            });
        }
    }
}

// ---------------------------------------------------------------------------
// Polygon triangulation (projected ear-clipping with fan fallback)
// ---------------------------------------------------------------------------

fn triangulate_polygon(pts: &[Vec3]) -> Vec<[usize; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[0, 1, 2]];
    }

    // Newell polygon normal.
    let mut normal = Vec3::ZERO;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        normal.x += (a.y - b.y) * (a.z + b.z);
        normal.y += (a.z - b.z) * (a.x + b.x);
        normal.z += (a.x - b.x) * (a.y + b.y);
    }
    let Some(unit_n) = normal.try_normalize() else {
        return fan_indices(n);
    };

    // Build orthonormal 2D projection frame `(u, v)` with `u x v = unit_n`.
    let helper = if unit_n.x.abs() < 0.9 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let u = helper.cross(unit_n).normalize();
    let v = unit_n.cross(u).normalize();
    let origin = pts[0];
    let pts2d: Vec<Vec2> = pts
        .iter()
        .map(|&p| {
            let d = p - origin;
            Vec2::new(d.dot(u), d.dot(v))
        })
        .collect();

    // Ensure positive signed area (CCW in 2D).
    let mut area2 = 0.0f32;
    for i in 0..n {
        let a = pts2d[i];
        let b = pts2d[(i + 1) % n];
        area2 += a.x * b.y - b.x * a.y;
    }
    let sign = if area2 < 0.0 { -1.0f32 } else { 1.0f32 };

    let mut remaining: Vec<usize> = (0..n).collect();
    let mut out = Vec::with_capacity(n - 2);
    let mut guard = n * n;

    while remaining.len() > 3 && guard > 0 {
        guard -= 1;
        let m = remaining.len();
        let mut clipped = false;
        for offset in 0..m {
            let i = (offset + 1) % m;
            let prev = remaining[(i + m - 1) % m];
            let curr = remaining[i];
            let next = remaining[(i + 1) % m];
            let a = pts2d[prev];
            let b = pts2d[curr];
            let c = pts2d[next];
            if cross2d(b - a, c - a) * sign <= 1e-10 {
                continue;
            }
            let mut contains_other = false;
            for (j, &other) in remaining.iter().enumerate() {
                if j == i || j == (i + m - 1) % m || j == (i + 1) % m {
                    continue;
                }
                if point_in_tri_2d(pts2d[other], a, b, c, sign) {
                    contains_other = true;
                    break;
                }
            }
            if !contains_other {
                out.push([prev, curr, next]);
                remaining.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }

    // Finish remaining loop (usually 3 verts, or fan fallback if self-intersecting).
    if remaining.len() >= 3 {
        for k in 1..remaining.len() - 1 {
            out.push([remaining[0], remaining[k], remaining[k + 1]]);
        }
    }
    out
}

fn fan_indices(n: usize) -> Vec<[usize; 3]> {
    (1..n - 1).map(|k| [0, k, k + 1]).collect()
}

fn cross2d(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

fn point_in_tri_2d(p: Vec2, a: Vec2, b: Vec2, c: Vec2, sign: f32) -> bool {
    let e0 = cross2d(b - a, p - a) * sign;
    let e1 = cross2d(c - b, p - b) * sign;
    let e2 = cross2d(a - c, p - c) * sign;
    e0 >= -1e-7 && e1 >= -1e-7 && e2 >= -1e-7
}

// ---------------------------------------------------------------------------
// Primvar / attribute interpolation sampler
// ---------------------------------------------------------------------------

struct PrimvarSampler<T> {
    values: Vec<T>,
    indices: Option<Vec<i32>>,
    interp: Interpolation,
}

impl<T: Copy> PrimvarSampler<T> {
    fn get(&self, face_idx: usize, corner_idx: usize, point_idx: usize) -> Option<T> {
        let slot = match self.interp {
            Interpolation::Constant => 0,
            Interpolation::Uniform => face_idx,
            Interpolation::Vertex | Interpolation::Varying => point_idx,
            Interpolation::FaceVarying => corner_idx,
        };
        let val_idx = match &self.indices {
            Some(idx_arr) => {
                let raw = *idx_arr.get(slot)?;
                if raw < 0 {
                    return None;
                }
                raw as usize
            }
            None => slot,
        };
        self.values.get(val_idx).copied()
    }
}

fn infer_interpolation(
    attr: &AttrSpec,
    effective_len: usize,
    num_points: usize,
    num_faces: usize,
    total_corners: usize,
    is_normals_attr: bool,
) -> Interpolation {
    if let Some(explicit) = attr.interpolation {
        return explicit;
    }
    if is_normals_attr {
        // Per USD spec, UsdGeomMesh `normals` defaults to `faceVarying` when length matches
        // face-vertex count, else falls back by cardinality.
        if effective_len == total_corners {
            return Interpolation::FaceVarying;
        }
        if effective_len == num_points {
            return Interpolation::Vertex;
        }
        if effective_len == num_faces {
            return Interpolation::Uniform;
        }
        return Interpolation::FaceVarying;
    }
    if effective_len == 1 {
        Interpolation::Constant
    } else if effective_len == total_corners {
        Interpolation::FaceVarying
    } else if effective_len == num_points {
        Interpolation::Vertex
    } else if effective_len == num_faces {
        Interpolation::Uniform
    } else {
        Interpolation::Constant
    }
}

#[allow(clippy::too_many_arguments)]
fn read_vec3_sampler(
    prim: &PrimSpec,
    val_name: &str,
    idx_name: Option<&str>,
    eval_time: Option<f64>,
    num_points: usize,
    num_faces: usize,
    total_corners: usize,
    is_normals_attr: bool,
) -> Option<PrimvarSampler<[f32; 3]>> {
    let attr = prim.attr(val_name)?;
    let values = attr.value_at_start(eval_time)?.to_vec3_f32_vec()?;
    if values.is_empty() {
        return None;
    }
    let indices = idx_name
        .and_then(|n| prim.attr(n))
        .and_then(|a| a.value_at_start(eval_time))
        .and_then(Value::to_i32_vec);
    let effective_len = indices.as_ref().map_or(values.len(), Vec::len);
    let interp = infer_interpolation(
        attr,
        effective_len,
        num_points,
        num_faces,
        total_corners,
        is_normals_attr,
    );
    Some(PrimvarSampler {
        values,
        indices,
        interp,
    })
}

fn read_vec2_sampler(
    prim: &PrimSpec,
    val_name: &str,
    idx_name: Option<&str>,
    eval_time: Option<f64>,
    num_points: usize,
    num_faces: usize,
    total_corners: usize,
) -> Option<PrimvarSampler<[f32; 2]>> {
    let attr = prim.attr(val_name)?;
    let values = attr.value_at_start(eval_time)?.to_vec2_f32_vec()?;
    if values.is_empty() {
        return None;
    }
    let indices = idx_name
        .and_then(|n| prim.attr(n))
        .and_then(|a| a.value_at_start(eval_time))
        .and_then(Value::to_i32_vec);
    let effective_len = indices.as_ref().map_or(values.len(), Vec::len);
    let interp = infer_interpolation(
        attr,
        effective_len,
        num_points,
        num_faces,
        total_corners,
        false,
    );
    Some(PrimvarSampler {
        values,
        indices,
        interp,
    })
}

fn read_f32_sampler(
    prim: &PrimSpec,
    val_name: &str,
    idx_name: Option<&str>,
    eval_time: Option<f64>,
    num_points: usize,
    num_faces: usize,
    total_corners: usize,
) -> Option<PrimvarSampler<f32>> {
    let attr = prim.attr(val_name)?;
    let values = attr.value_at_start(eval_time)?.to_f32_vec()?;
    if values.is_empty() {
        return None;
    }
    let indices = idx_name
        .and_then(|n| prim.attr(n))
        .and_then(|a| a.value_at_start(eval_time))
        .and_then(Value::to_i32_vec);
    let effective_len = indices.as_ref().map_or(values.len(), Vec::len);
    let interp = infer_interpolation(
        attr,
        effective_len,
        num_points,
        num_faces,
        total_corners,
        false,
    );
    Some(PrimvarSampler {
        values,
        indices,
        interp,
    })
}

// ---------------------------------------------------------------------------
// UsdPreviewSurface + UsdUVTexture material extraction
// ---------------------------------------------------------------------------

fn resolve_material_binding(prim: &PrimSpec, prim_path: &str) -> Option<String> {
    for rel_name in [
        "material:binding:preview",
        "material:binding",
        "material:binding:full",
    ] {
        if let Some(rel) = prim.rel(rel_name) {
            if let Some(first) = rel.targets.resolve().into_iter().next() {
                let resolved = resolve_sdf_path(prim_path, &first);
                if !resolved.is_empty() {
                    return Some(resolved);
                }
            }
        }
    }
    None
}

fn extract_material(
    mat_path: &str,
    mat_prim: &PrimSpec,
    prim_index: &HashMap<String, &PrimSpec>,
    eval_time: Option<f64>,
) -> UsdMaterial {
    let mut mat = UsdMaterial {
        path: mat_path.to_string(),
        name: mat_prim.name.clone(),
        ..UsdMaterial::default()
    };

    // Locate the UsdPreviewSurface shader prim.
    let shader = find_preview_surface_shader(mat_path, mat_prim, prim_index, eval_time);
    let Some((shader_path, shader_prim)) = shader else {
        return mat;
    };

    // Diffuse color + texture.
    if let Some(attr) = shader_prim.attr("inputs:diffuseColor") {
        if let Some(c) = attr.value_at_start(eval_time).and_then(Value::as_vec3_f32) {
            mat.diffuse_color = [
                c[0].clamp(0.0, 1.0),
                c[1].clamp(0.0, 1.0),
                c[2].clamp(0.0, 1.0),
            ];
        }
        if let Some(tex) = resolve_uv_texture(attr, &shader_path, prim_index, eval_time) {
            mat.diffuse_texture = Some(tex);
        }
    }

    // Metallic.
    if let Some(attr) = shader_prim.attr("inputs:metallic") {
        if let Some(v) = attr.value_at_start(eval_time).and_then(Value::as_f32) {
            mat.metallic = v.clamp(0.0, 1.0);
        }
        if let Some(tex) = resolve_uv_texture(attr, &shader_path, prim_index, eval_time) {
            mat.metallic_texture = Some(tex);
        }
    }

    // Roughness.
    if let Some(attr) = shader_prim.attr("inputs:roughness") {
        if let Some(v) = attr.value_at_start(eval_time).and_then(Value::as_f32) {
            mat.roughness = v.clamp(0.0, 1.0);
        }
        if let Some(tex) = resolve_uv_texture(attr, &shader_path, prim_index, eval_time) {
            mat.roughness_texture = Some(tex);
        }
    }

    // Emissive.
    if let Some(attr) = shader_prim.attr("inputs:emissiveColor") {
        if let Some(c) = attr.value_at_start(eval_time).and_then(Value::as_vec3_f32) {
            mat.emissive_color = [c[0].max(0.0), c[1].max(0.0), c[2].max(0.0)];
        }
        if let Some(tex) = resolve_uv_texture(attr, &shader_path, prim_index, eval_time) {
            mat.emissive_texture = Some(tex);
        }
    }

    // Opacity and opacityThreshold (alpha mask cutoff).
    if let Some(attr) = shader_prim.attr("inputs:opacity") {
        if let Some(v) = attr.value_at_start(eval_time).and_then(Value::as_f32) {
            mat.opacity = v.clamp(0.0, 1.0);
        }
        if let Some(tex) = resolve_uv_texture(attr, &shader_path, prim_index, eval_time) {
            mat.opacity_texture = Some(tex);
        }
    }
    if let Some(attr) = shader_prim.attr("inputs:opacityThreshold") {
        if let Some(v) = attr.value_at_start(eval_time).and_then(Value::as_f32) {
            mat.opacity_threshold = v.clamp(0.0, 1.0);
        }
    }

    // Normal map.
    if let Some(attr) = shader_prim.attr("inputs:normal") {
        if let Some(tex) = resolve_uv_texture(attr, &shader_path, prim_index, eval_time) {
            mat.normal_texture = Some(tex);
        }
    }

    // Occlusion map.
    if let Some(attr) = shader_prim.attr("inputs:occlusion") {
        if let Some(tex) = resolve_uv_texture(attr, &shader_path, prim_index, eval_time) {
            mat.occlusion_texture = Some(tex);
        }
    }

    mat
}

fn find_preview_surface_shader<'a>(
    mat_path: &str,
    mat_prim: &'a PrimSpec,
    prim_index: &HashMap<String, &'a PrimSpec>,
    eval_time: Option<f64>,
) -> Option<(String, &'a PrimSpec)> {
    // 1. Follow `outputs:surface.connect` on the Material prim.
    for out_name in [
        "outputs:surface",
        "outputs:glslfx:surface",
        "outputs:mtlx:surface",
    ] {
        if let Some(attr) = mat_prim.attr(out_name) {
            for target in attr.connections.resolve() {
                let resolved = resolve_sdf_path(mat_path, &target);
                let prim_path = split_property_path(&resolved)
                    .map(|(p, _)| p)
                    .unwrap_or(resolved.as_str());
                if let Some(&shader) = prim_index.get(prim_path) {
                    return Some((prim_path.to_string(), shader));
                }
            }
        }
    }

    // 2. Fallback: find a child Shader with `info:id == "UsdPreviewSurface"`.
    for child in &mat_prim.children {
        if child.type_name.as_deref() == Some("Shader") {
            let id = child
                .attr("info:id")
                .and_then(|a| a.value_at_start(eval_time))
                .and_then(Value::as_str);
            if id == Some("UsdPreviewSurface") {
                return Some((format!("{mat_path}/{}", child.name), child));
            }
        }
    }
    None
}

fn resolve_uv_texture(
    input_attr: &AttrSpec,
    shader_path: &str,
    prim_index: &HashMap<String, &PrimSpec>,
    eval_time: Option<f64>,
) -> Option<UsdTextureRef> {
    for target in input_attr.connections.resolve() {
        let resolved = resolve_sdf_path(shader_path, &target);
        let (target_prim_path, output_prop) = match split_property_path(&resolved) {
            Some((p, prop)) => (p, prop),
            None => (resolved.as_str(), "outputs:rgb"),
        };
        let Some(&tex_prim) = prim_index.get(target_prim_path) else {
            continue;
        };
        // Follow pass-through connections on Material/NodeGraph inputs (e.g. `</Mat.inputs:map>`).
        if tex_prim.type_name.as_deref() != Some("Shader") {
            if let Some(pass_attr) = tex_prim.attr(output_prop) {
                if let Some(file_str) = pass_attr
                    .value_at_start(eval_time)
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    return Some(UsdTextureRef {
                        asset_path: file_str.to_string(),
                        source_dir: pass_attr
                            .source_dir
                            .clone()
                            .or_else(|| tex_prim.source_dir.clone()),
                        channel: "rgb".to_string(),
                    });
                }
            }
            continue;
        }
        let Some(file_attr) = tex_prim.attr("inputs:file") else {
            continue;
        };
        let file_path = file_attr
            .value_at_start(eval_time)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                // Support `inputs:file.connect = </Mat.inputs:albedoFile>`!
                for conn in file_attr.connections.resolve() {
                    let c_res = resolve_sdf_path(target_prim_path, &conn);
                    if let Some((p, prop)) = split_property_path(&c_res) {
                        if let Some(&src_prim) = prim_index.get(p) {
                            if let Some(v) = src_prim
                                .attr(prop)
                                .and_then(|a| a.value_at_start(eval_time))
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                            {
                                return Some(v.to_string());
                            }
                        }
                    }
                }
                None
            });
        let Some(asset_path) = file_path else {
            continue;
        };
        let channel = output_prop
            .strip_prefix("outputs:")
            .unwrap_or(output_prop)
            .to_string();
        let source_dir: Option<PathBuf> = file_attr
            .source_dir
            .clone()
            .or_else(|| tex_prim.source_dir.clone());
        return Some(UsdTextureRef {
            asset_path,
            source_dir,
            channel,
        });
    }
    None
}

// ---------------------------------------------------------------------------
// SkelRoot / Skeleton / SkelAnimation extraction
// ---------------------------------------------------------------------------

fn resolve_skeleton_binding(
    prim: &PrimSpec,
    prim_path: &str,
    prim_index: &HashMap<String, &PrimSpec>,
) -> Option<String> {
    if let Some(rel) = prim.rel("skel:skeleton") {
        if let Some(first) = rel.targets.resolve().into_iter().next() {
            let resolved = resolve_sdf_path(prim_path, &first);
            if prim_index.contains_key(&resolved) {
                return Some(resolved);
            }
        }
    }
    // If this prim is a SkelRoot with a direct child Skeleton, bind it as fallback.
    if prim.type_name.as_deref() == Some("SkelRoot") {
        for child in &prim.children {
            if child.type_name.as_deref() == Some("Skeleton") {
                return Some(format!("{prim_path}/{}", child.name));
            }
        }
    }
    None
}

type SkeletonExtractResult = (Vec<UsdJoint>, Vec<UsdClip>, HashMap<String, (usize, usize)>);

fn extract_skeletons(
    prim_index: &HashMap<String, &PrimSpec>,
    basis: &StageBasis,
    eval_time: Option<f64>,
    tps: f64,
) -> SkeletonExtractResult {
    let mut joints = Vec::new();
    let mut clips = Vec::new();
    let mut offsets: HashMap<String, (usize, usize)> = HashMap::new();

    let mut skel_paths: Vec<&String> = prim_index
        .iter()
        .filter(|(_, p)| p.type_name.as_deref() == Some("Skeleton"))
        .map(|(path, _)| path)
        .collect();
    skel_paths.sort();

    for skel_path in skel_paths {
        let skel_prim = prim_index[skel_path];
        let Some(joint_names) = skel_prim
            .attr("joints")
            .and_then(|a| a.value_at_start(eval_time))
            .and_then(Value::to_string_vec)
        else {
            continue;
        };
        if joint_names.is_empty() {
            continue;
        }
        let bind_mats = skel_prim
            .attr("bindTransforms")
            .and_then(|a| a.value_at_start(eval_time))
            .and_then(Value::to_matrix4_vec)
            .unwrap_or_default();
        let rest_mats = skel_prim
            .attr("restTransforms")
            .and_then(|a| a.value_at_start(eval_time))
            .and_then(Value::to_matrix4_vec)
            .unwrap_or_default();

        let base_idx = joints.len();
        let mut local_map: HashMap<&str, usize> = HashMap::with_capacity(joint_names.len());
        for (i, jpath) in joint_names.iter().enumerate() {
            local_map.insert(jpath.as_str(), base_idx + i);
        }

        for (i, jpath) in joint_names.iter().enumerate() {
            let parent = jpath
                .rsplit_once('/')
                .and_then(|(parent_path, _)| local_map.get(parent_path).copied());
            let name = jpath
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or(jpath)
                .to_string();
            let bind_engine = bind_mats
                .get(i)
                .map(|m| basis.convert_matrix(usd_matrix_to_glam(m)))
                .unwrap_or(Mat4::IDENTITY);
            let inv_bind = safe_inverse(bind_engine);
            let rest_engine = rest_mats
                .get(i)
                .map(|m| basis.convert_matrix(usd_matrix_to_glam(m)))
                .unwrap_or(Mat4::IDENTITY);
            let (t, r, s) = decompose_trs(rest_engine);

            joints.push(UsdJoint {
                name,
                path: jpath.clone(),
                parent,
                translation: t,
                rotation: r,
                scale: s,
                inverse_bind: inv_bind.to_cols_array_2d(),
            });
        }
        offsets.insert(skel_path.clone(), (base_idx, joint_names.len()));

        // Extract linked SkelAnimation if authored on `skel:animationSource`.
        if let Some(rel) = skel_prim.rel("skel:animationSource") {
            if let Some(anim_target) = rel.targets.resolve().into_iter().next() {
                let anim_path = resolve_sdf_path(skel_path, &anim_target);
                if let Some(&anim_prim) = prim_index.get(&anim_path) {
                    if let Some(clip) = extract_skel_animation(anim_prim, &local_map, basis, tps) {
                        clips.push(clip);
                    }
                }
            }
        }
    }

    (joints, clips, offsets)
}

fn extract_skel_animation(
    anim_prim: &PrimSpec,
    joint_map: &HashMap<&str, usize>,
    basis: &StageBasis,
    tps: f64,
) -> Option<UsdClip> {
    let anim_joints = anim_prim
        .attr("joints")
        .and_then(|a| a.sample(None))
        .and_then(Value::to_string_vec)?;
    let inv_tps = if tps.is_finite() && tps > 0.0 {
        1.0 / tps
    } else {
        1.0 / 24.0
    };

    let mut channels = Vec::new();
    let mut duration = 0.0f32;

    // Translations
    if let Some(attr) = anim_prim.attr("translations") {
        let samples = collect_attr_samples(attr);
        if !samples.is_empty() {
            let mut per_joint: BTreeMap<usize, (Vec<f32>, Vec<[f32; 3]>)> = BTreeMap::new();
            for (time, val) in samples {
                let Some(arr) = val.to_vec3_f32_vec() else {
                    continue;
                };
                let sec = (time * inv_tps) as f32;
                duration = duration.max(sec);
                for (i, jname) in anim_joints.iter().enumerate() {
                    if let (Some(&jidx), Some(&t)) = (joint_map.get(jname.as_str()), arr.get(i)) {
                        let entry = per_joint.entry(jidx).or_default();
                        entry.0.push(sec);
                        entry.1.push(basis.convert_translation(t));
                    }
                }
            }
            for (joint_index, (times, vals)) in per_joint {
                channels.push(UsdChannel {
                    joint_index,
                    times,
                    values: UsdSample::Translation(vals),
                });
            }
        }
    }

    // Rotations
    if let Some(attr) = anim_prim.attr("rotations") {
        let samples = collect_attr_samples(attr);
        if !samples.is_empty() {
            let mut per_joint: BTreeMap<usize, (Vec<f32>, Vec<[f32; 4]>)> = BTreeMap::new();
            for (time, val) in samples {
                let Some(arr) = val.to_quat_wxyz_f32_vec() else {
                    continue;
                };
                let sec = (time * inv_tps) as f32;
                duration = duration.max(sec);
                for (i, jname) in anim_joints.iter().enumerate() {
                    if let (Some(&jidx), Some(&q)) = (joint_map.get(jname.as_str()), arr.get(i)) {
                        let q_glam = usd_quat_wxyz_to_glam([
                            q[0] as f64,
                            q[1] as f64,
                            q[2] as f64,
                            q[3] as f64,
                        ]);
                        let qc = basis.convert_quat_xyzw(q_glam);
                        let entry = per_joint.entry(jidx).or_default();
                        entry.0.push(sec);
                        entry.1.push([qc.x, qc.y, qc.z, qc.w]);
                    }
                }
            }
            for (joint_index, (times, vals)) in per_joint {
                channels.push(UsdChannel {
                    joint_index,
                    times,
                    values: UsdSample::Rotation(vals),
                });
            }
        }
    }

    // Scales
    if let Some(attr) = anim_prim.attr("scales") {
        let samples = collect_attr_samples(attr);
        if !samples.is_empty() {
            let mut per_joint: BTreeMap<usize, (Vec<f32>, Vec<[f32; 3]>)> = BTreeMap::new();
            for (time, val) in samples {
                let Some(arr) = val.to_vec3_f32_vec() else {
                    continue;
                };
                let sec = (time * inv_tps) as f32;
                duration = duration.max(sec);
                for (i, jname) in anim_joints.iter().enumerate() {
                    if let (Some(&jidx), Some(&s)) = (joint_map.get(jname.as_str()), arr.get(i)) {
                        let entry = per_joint.entry(jidx).or_default();
                        entry.0.push(sec);
                        entry.1.push(basis.convert_scale(s));
                    }
                }
            }
            for (joint_index, (times, vals)) in per_joint {
                channels.push(UsdChannel {
                    joint_index,
                    times,
                    values: UsdSample::Scale(vals),
                });
            }
        }
    }

    if channels.is_empty() {
        return None;
    }
    Some(UsdClip {
        name: anim_prim.name.clone(),
        duration,
        channels,
    })
}

fn collect_attr_samples(attr: &AttrSpec) -> Vec<(f64, &Value)> {
    if !attr.time_samples.is_empty() {
        attr.time_samples.iter().map(|(t, v)| (*t, v)).collect()
    } else if let Some(val) = &attr.default_value {
        vec![(0.0, val)]
    } else {
        Vec::new()
    }
}

type SkinInfluences = (Vec<[u16; 4]>, Vec<[f32; 4]>);

fn extract_mesh_skinning(
    prim: &PrimSpec,
    eval_time: Option<f64>,
    num_points: usize,
    joint_base: usize,
    joint_count: usize,
) -> Option<SkinInfluences> {
    let idx_attr = prim.attr("primvars:skel:jointIndices")?;
    let wgt_attr = prim.attr("primvars:skel:jointWeights")?;
    let raw_idx = idx_attr.value_at_start(eval_time)?.to_i32_vec()?;
    let raw_wgt = wgt_attr.value_at_start(eval_time)?.to_f32_vec()?;
    if raw_idx.is_empty() || raw_wgt.is_empty() {
        return None;
    }
    let elem_size = idx_attr
        .element_size
        .or(wgt_attr.element_size)
        .unwrap_or(1)
        .max(1);
    let is_constant = idx_attr.interpolation == Some(Interpolation::Constant)
        || (raw_idx.len() == elem_size && num_points > 1);

    let mut out_joints = Vec::with_capacity(num_points);
    let mut out_weights = Vec::with_capacity(num_points);

    for p in 0..num_points {
        let base = if is_constant { 0 } else { p * elem_size };
        let mut pairs: Vec<(u16, f32)> = Vec::with_capacity(elem_size);
        for k in 0..elem_size {
            let ji = raw_idx.get(base + k).copied().unwrap_or(0);
            let w = raw_wgt.get(base + k).copied().unwrap_or(0.0);
            if ji >= 0 && (ji as usize) < joint_count && w > 0.0 && w.is_finite() {
                pairs.push(((joint_base + ji as usize) as u16, w));
            }
        }
        pairs.sort_by(|a, b| b.1.total_cmp(&a.1));
        pairs.truncate(4);
        let sum: f32 = pairs.iter().map(|(_, w)| *w).sum();
        let mut j4 = [0u16; 4];
        let mut w4 = [0.0f32; 4];
        if sum > 1e-6 {
            for (slot, (j, w)) in pairs.into_iter().enumerate() {
                j4[slot] = j;
                w4[slot] = w / sum;
            }
        } else {
            j4[0] = joint_base as u16;
            w4[0] = 1.0;
        }
        out_joints.push(j4);
        out_weights.push(w4);
    }

    Some((out_joints, out_weights))
}
