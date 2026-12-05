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
}
