//! Native binary FBX. Blender runs only when the version is outside 7.1–7.7.

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use aether_core::{AnimChannel, AnimationClip, ChannelValues, Interpolation};
use aether_fbx::{FbxGeometry, FbxMaterial, FbxSample, FbxScene};
use aether_render::{IndexedMesh, Vertex};
use glam::{Quat, Vec3};

use super::{
    apply_channel_conventions, compute_scene_stats, normalize_or_scale_parts, DecodedImage,
    ImportOptions, ImportedJoint, ImportedPart, ImportedScene,
};

pub(super) enum LoadError {
    Unsupported,
    Failed(String),
}

pub(super) fn load(path: &Path, options: &ImportOptions) -> Result<ImportedScene, LoadError> {
    let bytes = fs::read(path)
        .map_err(|err| LoadError::Failed(format!("read {}: {err}", path.display())))?;
    let scene = match aether_fbx::parse(&bytes) {
        Ok(scene) => scene,
        Err(err) if err.is_unsupported() => return Err(LoadError::Unsupported),
        Err(err) => return Err(LoadError::Failed(err.to_string())),
    };
    if scene.geometries.is_empty() {
        return Err(LoadError::Failed(format!(
            "no valid Geometry blocks found in binary FBX {}",
            path.display()
        )));
    }
    Ok(to_imported(path, options, &scene))
}

fn to_imported(path: &Path, options: &ImportOptions, scene: &FbxScene) -> ImportedScene {
    let materials: HashMap<i64, &FbxMaterial> = scene.materials.iter().map(|m| (m.id, m)).collect();
    let images = vec![
        DecodedImage {
            width: 2,
            height: 2,
            rgba: [255, 255, 255, 255].repeat(4),
        },
        DecodedImage {
            width: 2,
            height: 2,
            rgba: [255, 255, 255, 255].repeat(4),
        },
    ];
    let mut parts = Vec::new();
    for geo in &scene.geometries {
        let model = scene.nodes.iter().find(|n| Some(n.id) == geo.model_id);
        let groups = material_groups(geo);
        for (mat_index, indices) in groups {
            let material = model
                .and_then(|m| m.material_ids.get(mat_index as usize))
                .and_then(|id| materials.get(id))
                .copied();
            parts.push(part_from(
                geo,
                model.map(|m| m.name.as_str()),
                material,
                mat_index,
                indices,
            ));
        }
    }
    let joints = scene
        .joints
        .iter()
        .map(|j| ImportedJoint {
            name: j.name.clone(),
            parent: j.parent,
            translation: j.translation,
            rotation: j.rotation,
            scale: j.scale,
            inverse_bind_matrix: j.inverse_bind,
        })
        .collect();
    let joint_of: HashMap<i64, usize> = scene
        .joints
        .iter()
        .enumerate()
        .map(|(i, j)| (j.id, i))
        .collect();
    let mut animations = Vec::new();
    for clip in &scene.clips {
        let mut channels = Vec::new();
        for ch in &clip.channels {
            let Some(&joint_index) = joint_of.get(&ch.node_id) else {
                continue;
            };
            let values = match &ch.values {
                FbxSample::Translation(v) => {
                    ChannelValues::Translation(v.iter().copied().map(Vec3::from_array).collect())
                }
                FbxSample::Rotation(v) => ChannelValues::Rotation(
                    v.iter()
                        .map(|q| Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize())
                        .collect(),
                ),
                FbxSample::Scale(v) => {
                    ChannelValues::Scale(v.iter().copied().map(Vec3::from_array).collect())
                }
            };
            channels.push(AnimChannel {
                joint_index,
                interpolation: if ch.step {
                    Interpolation::Step
                } else {
                    Interpolation::Linear
                },
                times: ch.times.clone(),
                values,
            });
        }
        if !channels.is_empty() {
            animations.push(AnimationClip {
                name: clip.name.clone(),
                duration: clip.duration,
                channels,
            });
        }
    }
    let mut conversions = scene.notes.clone();
    for tex in &scene.textures {
        let tex_path = if !tex.relative_file_name.is_empty() {
            tex.relative_file_name.as_str()
        } else {
            tex.file_name.as_str()
        };
        if !tex_path.is_empty() {
            conversions.push(format!("fbx_texture:{tex_path}"));
        }
    }
    let mut image_buf = images;
    conversions.extend(apply_channel_conventions(&mut image_buf, &parts, options));
    {
        let mut part_refs: Vec<&mut ImportedPart> = parts.iter_mut().collect();
        normalize_or_scale_parts(&mut part_refs, options);
    }
    let (bounds_min, bounds_max, total_vertices, total_triangles) = compute_scene_stats(&parts);
    ImportedScene {
        source_path: path.display().to_string(),
        format: "fbx_binary".into(),
        convention: options.convention,
        images: image_buf,
        parts,
        bounds_min,
        bounds_max,
        total_vertices,
        total_triangles,
        conversions_applied: conversions,
        skeleton_joints: joints,
        animations,
        morph_target_count: 0,
        morph_target_names: Vec::new(),
    }
}

fn material_groups(geo: &FbxGeometry) -> Vec<(i32, Vec<u32>)> {
    if geo.triangle_materials.is_empty() {
        return vec![(0, geo.indices.clone())];
    }
    let mut order = Vec::new();
    for mat in &geo.triangle_materials {
        if !order.contains(mat) {
            order.push(*mat);
        }
    }
    order
        .into_iter()
        .map(|mat| {
            let mut indices = Vec::new();
            for (tri, value) in geo.triangle_materials.iter().enumerate() {
                if *value == mat {
                    let start = tri * 3;
                    if start + 3 <= geo.indices.len() {
                        indices.extend_from_slice(&geo.indices[start..start + 3]);
                    }
                }
            }
            (mat, indices)
        })
        .filter(|(_, indices)| !indices.is_empty())
        .collect()
}

fn part_from(
    geo: &FbxGeometry,
    model_name: Option<&str>,
    material: Option<&FbxMaterial>,
    mat_index: i32,
    indices: Vec<u32>,
) -> ImportedPart {
    let uvs = geo
        .uv_sets
        .first()
        .filter(|set| set.coords.len() == geo.positions.len())
        .map(|set| set.coords.clone())
        .unwrap_or_else(|| vec![[0.0, 0.0]; geo.positions.len()]);
    let tangents = if geo.tangents.len() == geo.positions.len() {
        geo.tangents.clone()
    } else {
        Vec::new()
    };
    let skinned = geo.skin_joints.len() == geo.positions.len()
        && geo.skin_weights.len() == geo.positions.len();
    let vertices: Vec<Vertex> = geo
        .positions
        .iter()
        .zip(
            geo.normals
                .iter()
                .chain(std::iter::repeat(&[0.0, 1.0, 0.0])),
        )
        .map(|(position, normal)| Vertex {
            position: *position,
            normal: *normal,
        })
        .collect();
    let (base_color_factor, metallic, roughness, emission, alpha_blend) = match material {
        Some(m) => (
            m.base_color,
            m.metallic,
            m.roughness,
            m.emissive,
            m.opacity < 0.999,
        ),
        None => ([0.8, 0.8, 0.8], 0.0, 1.0, [0.0; 3], false),
    };
    let name = match model_name {
        Some(name) if mat_index == 0 => name.to_string(),
        Some(name) => format!("{name}_{mat_index}"),
        None => geo.name.clone(),
    };
    ImportedPart {
        name,
        mesh: IndexedMesh {
            vertices: vertices.clone(),
            indices,
            emission,
        },
        texcoords: uvs,
        tangents,
        base_color: Some(0),
        metallic_roughness: Some(1),
        emissive: None,
        normal: None,
        occlusion: None,
        normal_scale: 1.0,
        alpha_cutoff: 0.0,
        double_sided: false,
        alpha_blend,
        base_color_factor,
        metallic_factor: metallic,
        roughness_factor: roughness,
        skin_joints: if skinned {
            geo.skin_joints.clone()
        } else {
            Vec::new()
        },
        skin_weights: if skinned {
            geo.skin_weights.clone()
        } else {
            Vec::new()
        },
        bind_vertices: if skinned { vertices } else { Vec::new() },
        node_name: model_name.map(str::to_string),
        mesh_name: Some(geo.name.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{import_asset, ImportOptions};
    use std::fs;

    fn header(version: u32) -> Vec<u8> {
        let mut buf = b"Kaydara FBX Binary  \x00\x1a\x00".to_vec();
        buf.extend_from_slice(&version.to_le_bytes());
        buf
    }

    #[test]
    fn truncated_binary_fbx_does_not_call_blender() {
        let dir = std::env::temp_dir().join(format!("aether_fbx_trunc_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cut.fbx");
        fs::write(&path, header(7400)).unwrap();
        let err = import_asset(&path, &ImportOptions::default()).unwrap_err();
        assert!(err.starts_with("AE-IMP-0610"), "{err}");
        assert!(!err.contains("Blender"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsupported_binary_fbx_falls_back_to_blender() {
        let dir = std::env::temp_dir().join(format!("aether_fbx_old_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.fbx");
        fs::write(&path, header(6100)).unwrap();
        match import_asset(&path, &ImportOptions::default()) {
            Ok(scene) => assert!(scene.format.contains("blender"), "{}", scene.format),
            Err(err) => assert!(
                err.contains("Blender") || err.contains("transcode"),
                "{err}"
            ),
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn z_up_preset_does_not_rotate_native_fbx_again() {
        use aether_core::asset_meta::AssetRegistry;
        use serde_json::Value;
        use std::collections::BTreeMap;

        let dir = std::env::temp_dir().join(format!("aether_fbx_axis_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("up.fbx");
        fs::write(&path, y_up_metre_triangle()).unwrap();
        let mut settings = BTreeMap::new();
        settings.insert("up_axis".into(), Value::from("Z"));
        AssetRegistry::load_or_create_meta(&path, "mesh", Some(settings)).unwrap();
        let scene = import_asset(&path, &ImportOptions::default()).unwrap();
        let p = scene.parts[0].mesh.vertices[0].position;
        assert!(
            p[0].abs() < 1e-4 && p[1].abs() < 1e-4 && (p[2] - 1.0).abs() < 1e-4,
            "preset Z-up rotated an already Y-up mesh: {p:?}"
        );
        assert!(scene
            .conversions_applied
            .iter()
            .any(|n| n == "fbx_preset_up_axis_skipped"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// UnitScaleFactor 100, UpAxis Y. The first vertex is (0, 0, 1) metres.
    fn y_up_metre_triangle() -> Vec<u8> {
        fn s(text: &str) -> Vec<u8> {
            let b = text.as_bytes();
            let mut out = vec![b'S'];
            out.extend_from_slice(&(b.len() as u32).to_le_bytes());
            out.extend_from_slice(b);
            out
        }
        fn f64s(vals: &[f64]) -> Vec<u8> {
            let mut raw = Vec::new();
            for v in vals {
                raw.extend_from_slice(&v.to_le_bytes());
            }
            let mut out = vec![b'd'];
            out.extend_from_slice(&(vals.len() as u32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            out.extend_from_slice(&raw);
            out
        }
        fn i32s(vals: &[i32]) -> Vec<u8> {
            let mut raw = Vec::new();
            for v in vals {
                raw.extend_from_slice(&v.to_le_bytes());
            }
            let mut out = vec![b'i'];
            out.extend_from_slice(&(vals.len() as u32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            out.extend_from_slice(&raw);
            out
        }
        fn i32(v: i32) -> Vec<u8> {
            let mut out = vec![b'I'];
            out.extend_from_slice(&v.to_le_bytes());
            out
        }
        fn i64(v: i64) -> Vec<u8> {
            let mut out = vec![b'L'];
            out.extend_from_slice(&v.to_le_bytes());
            out
        }
        fn f64(v: f64) -> Vec<u8> {
            let mut out = vec![b'D'];
            out.extend_from_slice(&v.to_le_bytes());
            out
        }
        fn node(name: &str, props: &[Vec<u8>], children: &[Vec<u8>]) -> Vec<u8> {
            let mut body = Vec::new();
            for p in props {
                body.extend_from_slice(p);
            }
            let prop_len = body.len();
            let nprops = props.len();
            for child in children {
                body.extend_from_slice(child);
            }
            if !children.is_empty() {
                body.extend(std::iter::repeat_n(0u8, 13));
            }
            let name_b = name.as_bytes();
            let end = 13 + name_b.len() + body.len();
            let mut out = Vec::new();
            out.extend_from_slice(&(end as u32).to_le_bytes());
            out.extend_from_slice(&(nprops as u32).to_le_bytes());
            out.extend_from_slice(&(prop_len as u32).to_le_bytes());
            out.push(name_b.len() as u8);
            out.extend_from_slice(name_b);
            out.extend_from_slice(&body);
            out
        }
        fn place(buf: &mut Vec<u8>, node: &[u8]) {
            let start = buf.len();
            buf.extend_from_slice(node);
            fix_offsets(buf, start);
        }
        fn fix_offsets(buf: &mut [u8], start: usize) {
            let rel_end = u32::from_le_bytes(buf[start..start + 4].try_into().unwrap());
            let abs_end = start as u32 + rel_end;
            buf[start..start + 4].copy_from_slice(&abs_end.to_le_bytes());
            let name_len = buf[start + 12] as usize;
            let mut cursor = start + 13 + name_len;
            let prop_len =
                u32::from_le_bytes(buf[start + 8..start + 12].try_into().unwrap()) as usize;
            cursor += prop_len;
            while cursor + 13 <= abs_end as usize && cursor + 13 < buf.len() {
                let child_end = u32::from_le_bytes(buf[cursor..cursor + 4].try_into().unwrap());
                let child_props =
                    u32::from_le_bytes(buf[cursor + 4..cursor + 8].try_into().unwrap());
                let child_proplen =
                    u32::from_le_bytes(buf[cursor + 8..cursor + 12].try_into().unwrap());
                if child_end == 0 && child_props == 0 && child_proplen == 0 {
                    break;
                }
                fix_offsets(buf, cursor);
                let new_end =
                    u32::from_le_bytes(buf[cursor..cursor + 4].try_into().unwrap()) as usize;
                if new_end <= cursor {
                    break;
                }
                cursor = new_end;
            }
        }
        let settings = node(
            "GlobalSettings",
            &[],
            &[node(
                "Properties70",
                &[],
                &[
                    node(
                        "P",
                        &[s("UnitScaleFactor"), s("double"), s(""), s(""), f64(100.0)],
                        &[],
                    ),
                    node(
                        "P",
                        &[s("UpAxis"), s("int"), s("Integer"), s(""), i32(1)],
                        &[],
                    ),
                    node(
                        "P",
                        &[s("UpAxisSign"), s("int"), s("Integer"), s(""), i32(1)],
                        &[],
                    ),
                ],
            )],
        );
        let verts = f64s(&[0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0]);
        let polys = i32s(&[0, 1, !2]);
        let geometry = node(
            "Geometry",
            &[i64(1), s("Tri\0\u{1}Geometry"), s("Mesh")],
            &[
                node("Vertices", &[verts], &[]),
                node("PolygonVertexIndex", &[polys], &[]),
            ],
        );
        let model = node("Model", &[i64(2), s("Tri\0\u{1}Model"), s("Mesh")], &[]);
        let objects = node("Objects", &[], &[geometry, model]);
        let connections = node(
            "Connections",
            &[],
            &[node("C", &[s("OO"), i64(1), i64(2)], &[])],
        );
        let mut buf = b"Kaydara FBX Binary  \x00\x1a\x00".to_vec();
        buf.extend_from_slice(&7400u32.to_le_bytes());
        place(&mut buf, &settings);
        place(&mut buf, &objects);
        place(&mut buf, &connections);
        buf.extend(std::iter::repeat_n(0u8, 13));
        buf
    }
}
