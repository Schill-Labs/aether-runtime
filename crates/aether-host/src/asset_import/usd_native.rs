//! Native pure-Rust USD (`.usda` / `.usdc`) adapter into `ImportedScene`.
//!
//! Tries `aether_usd` first so headless imports do not require Blender, falling back to
//! `transcode_via_blender` only when the native reader fails.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use aether_core::{AnimChannel, AnimationClip, ChannelValues, Interpolation};
use aether_render::{IndexedMesh, Vertex, MAX_INSTANCES};
use aether_usd::{UsdMaterial, UsdSample, UsdScene, UsdTextureRef};
use glam::{Quat, Vec3};

use super::{
    apply_channel_conventions, check_drm_path, compute_scene_stats, compute_tangents,
    decode_images_batch, linear_rgba_to_srgb_bytes, normalize_or_scale_parts, resolve_uri_path,
    transcode_via_blender, DecodedImage, ImportOptions, ImportedJoint, ImportedPart, ImportedScene,
    PendingImage,
};

pub(super) fn load_or_fallback(
    path: &Path,
    options: &ImportOptions,
) -> Result<ImportedScene, String> {
    match load(path, options) {
        Ok(scene) => Ok(scene),
        Err(native_err) => match transcode_via_blender(path, "usd", options) {
            Ok(scene) => Ok(scene),
            Err(blender_err) => Err(format!(
                "{blender_err} (native USD reader also failed: {native_err})"
            )),
        },
    }
}

pub(super) fn load(path: &Path, options: &ImportOptions) -> Result<ImportedScene, String> {
    let bytes = fs::read(path).map_err(|e| format!("read usd '{}': {e}", path.display()))?;
    let is_binary = aether_usd::is_usdc_bytes(&bytes);
    let scene =
        aether_usd::parse_bytes(&bytes, Some(path.to_path_buf())).map_err(|e| e.to_string())?;
    if scene.meshes.is_empty() {
        return Err(format!(
            "no triangle meshes found in USD {}",
            path.display()
        ));
    }
    if scene.meshes.len() >= MAX_INSTANCES as usize {
        return Err(format!(
            "imported USD exceeds MAX_INSTANCES ({MAX_INSTANCES}) primitives"
        ));
    }
    to_imported(path, options, &scene, is_binary)
}

fn to_imported(
    path: &Path,
    options: &ImportOptions,
    scene: &UsdScene,
    is_binary: bool,
) -> Result<ImportedScene, String> {
    let fallback_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut conversions = scene.notes.clone();

    // Collect unique local texture files referenced by UsdUVTexture shaders.
    let mut path_to_pending: HashMap<PathBuf, usize> = HashMap::new();
    let mut pending: Vec<PendingImage> = Vec::new();
    let mut resolve_tex = |tex: &Option<UsdTextureRef>| -> Result<Option<(usize, String)>, String> {
        let Some(tref) = tex else {
            return Ok(None);
        };
        let base_dir = tref.source_dir.as_deref().unwrap_or(fallback_dir);
        let resolved = match resolve_uri_path(base_dir, &tref.asset_path) {
            Ok(p) => p,
            Err(err) => {
                // Propagate security / traversal / DRM refusals cleanly.
                if err.contains("traversal")
                    || err.contains("absolute")
                    || err.contains("scheme")
                    || err.contains("backslash")
                    || err.contains("null byte")
                {
                    return Err(err);
                }
                conversions.push(format!("usd_texture_skipped:{}", tref.asset_path));
                return Ok(None);
            }
        };
        check_drm_path(&resolved)?;
        if !resolved.is_file() {
            conversions.push(format!("usd_texture_missing:{}", tref.asset_path));
            return Ok(None);
        }
        let id = if let Some(&existing) = path_to_pending.get(&resolved) {
            existing
        } else {
            let next_id = pending.len();
            path_to_pending.insert(resolved.clone(), next_id);
            pending.push(PendingImage::File(resolved));
            next_id
        };
        Ok(Some((id, tref.channel.clone())))
    };

    #[derive(Clone, Default)]
    struct MatSlots {
        diffuse: Option<(usize, String)>,
        metallic: Option<(usize, String)>,
        roughness: Option<(usize, String)>,
        emissive: Option<(usize, String)>,
        opacity: Option<(usize, String)>,
        normal: Option<(usize, String)>,
        occlusion: Option<(usize, String)>,
    }

    let mut mat_slots = Vec::with_capacity(scene.materials.len());
    for mat in &scene.materials {
        mat_slots.push(MatSlots {
            diffuse: resolve_tex(&mat.diffuse_texture)?,
            metallic: resolve_tex(&mat.metallic_texture)?,
            roughness: resolve_tex(&mat.roughness_texture)?,
            emissive: resolve_tex(&mat.emissive_texture)?,
            opacity: resolve_tex(&mat.opacity_texture)?,
            normal: resolve_tex(&mat.normal_texture)?,
            occlusion: resolve_tex(&mat.occlusion_texture)?,
        });
    }

    let mut images = decode_images_batch(&pending, options.max_texture_dim)?;

    let mut solid_cache: HashMap<[u8; 4], usize> = HashMap::new();
    let mut intern_solid = |imgs: &mut Vec<DecodedImage>, rgba: [u8; 4]| -> usize {
        if let Some(&id) = solid_cache.get(&rgba) {
            return id;
        }
        let id = imgs.len();
        imgs.push(DecodedImage {
            width: 2,
            height: 2,
            rgba: rgba.repeat(4),
        });
        solid_cache.insert(rgba, id);
        id
    };

    // Pre-build glTF-compatible PBR texture slot indices per material (packing metallic/roughness
    // and folding opacity into base color alpha when separate textures are authored).
    #[derive(Clone)]
    struct ResolvedMat {
        base_color: usize,
        metallic_roughness: usize,
        emissive: Option<usize>,
        normal: Option<usize>,
        occlusion: Option<usize>,
        base_color_factor: [f32; 3],
        metallic_factor: f32,
        roughness_factor: f32,
        emission: [f32; 3],
        alpha_cutoff: f32,
        alpha_blend: bool,
    }

    let mut resolved_mats: Vec<ResolvedMat> = Vec::with_capacity(scene.materials.len());
    for (mat, slots) in scene.materials.iter().zip(&mat_slots) {
        let opacity = mat.opacity.clamp(0.0, 1.0);
        let base_color = if let Some((diff_id, _)) = &slots.diffuse {
            if let Some((op_id, op_ch)) = &slots.opacity {
                combine_diffuse_opacity(&mut images, *diff_id, *op_id, op_ch)
            } else {
                *diff_id
            }
        } else {
            let srgb = linear_rgba_to_srgb_bytes([
                mat.diffuse_color[0],
                mat.diffuse_color[1],
                mat.diffuse_color[2],
                opacity,
            ]);
            intern_solid(&mut images, srgb)
        };
        let base_color_factor = if slots.diffuse.is_some() {
            [1.0, 1.0, 1.0]
        } else {
            mat.diffuse_color
        };

        let (metallic_roughness, metallic_factor, roughness_factor) = pack_metallic_roughness(
            &mut images,
            &mut intern_solid,
            mat,
            &slots.metallic,
            &slots.roughness,
            &slots.occlusion,
        );

        let alpha_cutoff = mat.opacity_threshold.clamp(0.0, 1.0);
        let alpha_blend = alpha_cutoff <= 0.0 && (opacity < 0.999 || slots.opacity.is_some());

        resolved_mats.push(ResolvedMat {
            base_color,
            metallic_roughness,
            emissive: slots.emissive.as_ref().map(|(id, _)| *id),
            normal: slots.normal.as_ref().map(|(id, _)| *id),
            occlusion: slots.occlusion.as_ref().map(|(id, _)| *id),
            base_color_factor,
            metallic_factor,
            roughness_factor,
            emission: mat.emissive_color,
            alpha_cutoff,
            alpha_blend,
        });
    }

    let mut parts = Vec::with_capacity(scene.meshes.len());
    for mesh in &scene.meshes {
        let node_name = scene.nodes.get(mesh.node_index).map(|n| n.name.clone());

        // Flip USD bottom-left (s, t) UVs to Aether/glTF top-left [s, 1.0 - t].
        let texcoords: Vec<[f32; 2]> = if mesh.uvs.len() == mesh.positions.len() {
            mesh.uvs.iter().map(|&[s, t]| [s, 1.0 - t]).collect()
        } else {
            vec![[0.0, 0.0]; mesh.positions.len()]
        };

        let (
            base_color,
            metallic_roughness,
            emissive,
            normal,
            occlusion,
            base_color_factor,
            metallic_factor,
            roughness_factor,
            emission,
            alpha_cutoff,
            alpha_blend,
        ) = if let Some(mat) = mesh.material_index.and_then(|id| resolved_mats.get(id)) {
            (
                Some(mat.base_color),
                Some(mat.metallic_roughness),
                mat.emissive,
                mat.normal,
                mat.occlusion,
                mat.base_color_factor,
                mat.metallic_factor,
                mat.roughness_factor,
                mat.emission,
                mat.alpha_cutoff,
                mat.alpha_blend,
            )
        } else {
            let color = mesh.display_color.unwrap_or([0.8, 0.8, 0.8]);
            let opacity = mesh.display_opacity.unwrap_or(1.0);
            let bc = intern_solid(
                &mut images,
                linear_rgba_to_srgb_bytes([color[0], color[1], color[2], opacity]),
            );
            let mr = intern_solid(&mut images, [255, 166, 0, 255]);
            (
                Some(bc),
                Some(mr),
                None,
                None,
                None,
                color,
                0.0,
                0.65,
                [0.0; 3],
                0.0,
                opacity < 0.999,
            )
        };

        let tangents = if normal.is_some() {
            compute_tangents(&mesh.positions, &mesh.normals, &texcoords, &mesh.indices)
        } else {
            Vec::new()
        };

        let vertices: Vec<Vertex> = mesh
            .positions
            .iter()
            .zip(mesh.normals.iter())
            .map(|(&position, &normal)| Vertex { position, normal })
            .collect();
        let skinned = mesh.skin_joints.len() == vertices.len()
            && mesh.skin_weights.len() == vertices.len()
            && !mesh.skin_joints.is_empty();

        parts.push(ImportedPart {
            name: mesh.name.clone(),
            mesh: IndexedMesh {
                vertices: vertices.clone(),
                indices: mesh.indices.clone(),
                emission,
            },
            texcoords,
            tangents,
            base_color,
            metallic_roughness,
            emissive,
            normal,
            occlusion,
            normal_scale: 1.0,
            alpha_cutoff,
            double_sided: mesh.double_sided,
            alpha_blend,
            base_color_factor,
            metallic_factor,
            roughness_factor,
            skin_joints: if skinned {
                mesh.skin_joints.clone()
            } else {
                Vec::new()
            },
            skin_weights: if skinned {
                mesh.skin_weights.clone()
            } else {
                Vec::new()
            },
            bind_vertices: if skinned { vertices } else { Vec::new() },
            node_name,
            mesh_name: Some(mesh.mesh_name.clone()),
        });
    }

    let skeleton_joints: Vec<ImportedJoint> = scene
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

    let animations: Vec<AnimationClip> = scene
        .clips
        .iter()
        .map(|clip| AnimationClip {
            name: clip.name.clone(),
            duration: clip.duration,
            channels: clip
                .channels
                .iter()
                .map(|ch| AnimChannel {
                    joint_index: ch.joint_index,
                    interpolation: Interpolation::Linear,
                    times: ch.times.clone(),
                    values: match &ch.values {
                        UsdSample::Translation(v) => ChannelValues::Translation(
                            v.iter().copied().map(Vec3::from_array).collect(),
                        ),
                        UsdSample::Rotation(v) => ChannelValues::Rotation(
                            v.iter()
                                .map(|q| Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize())
                                .collect(),
                        ),
                        UsdSample::Scale(v) => {
                            ChannelValues::Scale(v.iter().copied().map(Vec3::from_array).collect())
                        }
                    },
                })
                .collect(),
        })
        .collect();

    conversions.extend(apply_channel_conventions(&mut images, &parts, options));
    {
        let mut part_refs: Vec<&mut ImportedPart> = parts.iter_mut().collect();
        normalize_or_scale_parts(&mut part_refs, options);
    }
    let (bounds_min, bounds_max, total_vertices, total_triangles) = compute_scene_stats(&parts);

    Ok(ImportedScene {
        source_path: path.display().to_string(),
        format: if is_binary { "usdc" } else { "usda" }.into(),
        convention: options.convention,
        images,
        parts,
        bounds_min,
        bounds_max,
        total_vertices,
        total_triangles,
        conversions_applied: conversions,
        skeleton_joints,
        animations,
        morph_target_count: 0,
        morph_target_names: Vec::new(),
    })
}

fn channel_index(channel: &str) -> usize {
    match channel {
        "g" => 1,
        "b" => 2,
        "a" => 3,
        _ => 0,
    }
}

fn sample_channel(img: &DecodedImage, x: u32, y: u32, ch: usize) -> u8 {
    let sx = x.min(img.width.saturating_sub(1));
    let sy = y.min(img.height.saturating_sub(1));
    let idx = ((sy * img.width + sx) * 4) as usize + ch.min(3);
    img.rgba.get(idx).copied().unwrap_or(255)
}

fn combine_diffuse_opacity(
    images: &mut Vec<DecodedImage>,
    diff_id: usize,
    op_id: usize,
    op_channel: &str,
) -> usize {
    if diff_id == op_id && op_channel == "a" {
        return diff_id;
    }
    let Some(diff) = images.get(diff_id).cloned() else {
        return diff_id;
    };
    let Some(op) = images.get(op_id).cloned() else {
        return diff_id;
    };
    let ch = channel_index(op_channel);
    let mut rgba = diff.rgba;
    for y in 0..diff.height {
        let oy = if diff.height > 0 {
            (y as u64 * op.height as u64 / diff.height as u64) as u32
        } else {
            0
        };
        for x in 0..diff.width {
            let ox = if diff.width > 0 {
                (x as u64 * op.width as u64 / diff.width as u64) as u32
            } else {
                0
            };
            let dst = ((y * diff.width + x) * 4) as usize + 3;
            if dst < rgba.len() {
                rgba[dst] = sample_channel(&op, ox, oy, ch);
            }
        }
    }
    let id = images.len();
    images.push(DecodedImage {
        width: diff.width,
        height: diff.height,
        rgba,
    });
    id
}

fn pack_metallic_roughness<F>(
    images: &mut Vec<DecodedImage>,
    intern_solid: &mut F,
    mat: &UsdMaterial,
    metallic_tex: &Option<(usize, String)>,
    roughness_tex: &Option<(usize, String)>,
    occlusion_tex: &Option<(usize, String)>,
) -> (usize, f32, f32)
where
    F: FnMut(&mut Vec<DecodedImage>, [u8; 4]) -> usize,
{
    // Fast path: neither metallic nor roughness is textured.
    if metallic_tex.is_none() && roughness_tex.is_none() {
        let rough_u8 = (mat.roughness.clamp(0.0, 1.0) * 255.0).round() as u8;
        let metal_u8 = (mat.metallic.clamp(0.0, 1.0) * 255.0).round() as u8;
        let id = intern_solid(images, [255, rough_u8, metal_u8, 255]);
        return (id, mat.metallic, mat.roughness);
    }

    // Fast path: single already-packed glTF ORM/MR image (`roughness=g`, `metallic=b`).
    if let (Some((mid, mch)), Some((rid, rch))) = (metallic_tex, roughness_tex) {
        if mid == rid && rch == "g" && mch == "b" {
            return (*mid, 1.0, 1.0);
        }
    }

    // Compose R=occlusion, G=roughness, B=metallic, A=255 into one packed RGBA image.
    let mut width = 1u32;
    let mut height = 1u32;
    for slot in [roughness_tex, metallic_tex, occlusion_tex]
        .into_iter()
        .flatten()
    {
        if let Some(img) = images.get(slot.0) {
            width = width.max(img.width);
            height = height.max(img.height);
        }
    }

    let r_src = occlusion_tex
        .as_ref()
        .and_then(|(id, ch)| images.get(*id).cloned().map(|img| (img, channel_index(ch))));
    let g_src = roughness_tex
        .as_ref()
        .and_then(|(id, ch)| images.get(*id).cloned().map(|img| (img, channel_index(ch))));
    let b_src = metallic_tex
        .as_ref()
        .and_then(|(id, ch)| images.get(*id).cloned().map(|img| (img, channel_index(ch))));

    let default_g = (mat.roughness.clamp(0.0, 1.0) * 255.0).round() as u8;
    let default_b = (mat.metallic.clamp(0.0, 1.0) * 255.0).round() as u8;

    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for y in 0..height {
        for x in 0..width {
            let sample = |src: &Option<(DecodedImage, usize)>, fallback: u8| -> u8 {
                let Some((img, ch)) = src else {
                    return fallback;
                };
                let sx = (x as u64 * img.width as u64 / width as u64) as u32;
                let sy = (y as u64 * img.height as u64 / height as u64) as u32;
                sample_channel(img, sx, sy, *ch)
            };
            rgba.extend_from_slice(&[
                sample(&r_src, 255),
                sample(&g_src, default_g),
                sample(&b_src, default_b),
                255,
            ]);
        }
    }
    let id = images.len();
    images.push(DecodedImage {
        width,
        height,
        rgba,
    });
    let mf = if metallic_tex.is_some() {
        1.0
    } else {
        mat.metallic
    };
    let rf = if roughness_tex.is_some() {
        1.0
    } else {
        mat.roughness
    };
    (id, mf, rf)
}

#[cfg(test)]
mod tests {
    use super::super::{import_asset, ImportOptions};
    use std::fs;
    use std::path::{Path, PathBuf};

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("aether_usd_host_{name}_{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_tiny_png(path: &Path, rgba: [u8; 4]) {
        let mut buf = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut buf, 2, 2);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&rgba.repeat(4)).unwrap();
        }
        fs::write(path, buf).unwrap();
    }

    #[test]
    fn host_imports_usda_natively_without_blender_and_loads_textures() {
        let dir = Scratch::new("native_usda");
        write_tiny_png(&dir.0.join("albedo.png"), [200, 50, 40, 255]);
        write_tiny_png(&dir.0.join("normal.png"), [128, 128, 255, 255]);

        let usda = r#"#usda 1.0
(
    upAxis = "Z"
    metersPerUnit = 0.01
    defaultPrim = "Root"
)

def Xform "Root" {
    double3 xformOp:translate = (0, 0, 100)
    uniform token[] xformOpOrder = ["xformOp:translate"]

    def Mesh "Quad" {
        point3f[] points = [(0, 0, 0), (100, 0, 0), (100, 100, 0), (0, 100, 0)]
        int[] faceVertexCounts = [4]
        int[] faceVertexIndices = [0, 1, 2, 3]
        texCoord2f[] primvars:st = [(0, 0), (1, 0), (1, 1), (0, 1)] (
            interpolation = "vertex"
        )
        rel material:binding = </Root/Mat>
    }

    def Material "Mat" {
        token outputs:surface.connect = </Root/Mat/Preview.outputs:surface>

        def Shader "Preview" {
            uniform token info:id = "UsdPreviewSurface"
            color3f inputs:diffuseColor.connect = </Root/Mat/AlbedoTex.outputs:rgb>
            normal3f inputs:normal.connect = </Root/Mat/NormalTex.outputs:rgb>
            float inputs:metallic = 0.25
            float inputs:roughness = 0.6
        }

        def Shader "AlbedoTex" {
            uniform token info:id = "UsdUVTexture"
            asset inputs:file = @albedo.png@
            float3 outputs:rgb
        }

        def Shader "NormalTex" {
            uniform token info:id = "UsdUVTexture"
            asset inputs:file = @normal.png@
            float3 outputs:rgb
        }
    }
}
"#;
        let usd_path = dir.0.join("quad.usda");
        fs::write(&usd_path, usda).unwrap();

        let scene = import_asset(&usd_path, &ImportOptions::default()).unwrap();
        assert_eq!(scene.format, "usda");
        assert_eq!(scene.parts.len(), 1);
        assert_eq!(scene.total_vertices, 4);
        assert_eq!(scene.total_triangles, 2);

        let part = &scene.parts[0];
        // Z-up + metersPerUnit 0.01 + translate (0, 0, 100): every vertex should sit at Y = 1.0 m!
        for v in &part.mesh.vertices {
            assert!(
                (v.position[1] - 1.0).abs() < 1e-4,
                "expected Y = 1.0m after Z-up cm->m conversion, got {:?}",
                v.position
            );
        }
        // Normal map decoded + tangents computed.
        assert!(part.base_color.is_some());
        assert!(part.normal.is_some());
        assert_eq!(part.tangents.len(), part.mesh.vertices.len());
        // UV V flipped from USD bottom-left (0, 0) -> top-left (0, 1).
        assert!(part.texcoords.iter().any(|uv| (uv[1] - 1.0).abs() < 1e-4));
        // GPU upload adapter works unchanged.
        let (meshes, materials, instances) = scene.gpu_materials();
        assert_eq!(meshes.len(), 1);
        assert_eq!(materials.len(), 1);
        assert_eq!(instances.len(), 1);
    }

    #[test]
    fn host_falls_back_cleanly_on_invalid_usd() {
        let dir = Scratch::new("invalid_usd");
        let path = dir.0.join("empty.usd");
        fs::write(&path, b"").unwrap();
        let err = import_asset(&path, &ImportOptions::default()).unwrap_err();
        assert!(err.contains("file is empty"), "{err}");
        assert!(err.contains("native USD reader also failed"), "{err}");
    }

    #[test]
    fn host_packs_separate_metallic_and_roughness_textures() {
        let dir = Scratch::new("mr_pack");
        write_tiny_png(&dir.0.join("rough.png"), [180, 180, 180, 255]);
        write_tiny_png(&dir.0.join("metal.png"), [64, 64, 64, 255]);
        let usda = r#"#usda 1.0
(
    upAxis = "Y"
    metersPerUnit = 1.0
)
def Mesh "Tri" {
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    rel material:binding = </Mat>
}
def Material "Mat" {
    token outputs:surface.connect = </Mat/PBR.outputs:surface>
    def Shader "PBR" {
        uniform token info:id = "UsdPreviewSurface"
        float inputs:roughness.connect = </Mat/RoughTex.outputs:r>
        float inputs:metallic.connect = </Mat/MetalTex.outputs:r>
    }
    def Shader "RoughTex" {
        uniform token info:id = "UsdUVTexture"
        asset inputs:file = @rough.png@
        float outputs:r
    }
    def Shader "MetalTex" {
        uniform token info:id = "UsdUVTexture"
        asset inputs:file = @metal.png@
        float outputs:r
    }
}
"#;
        let path = dir.0.join("mr.usda");
        fs::write(&path, usda).unwrap();
        let scene = import_asset(&path, &ImportOptions::default()).unwrap();
        let mr_id = scene.parts[0].metallic_roughness.unwrap();
        let mr = &scene.images[mr_id];
        // glTF layout: R=255 (occlusion), G=180 (roughness), B=64 (metallic), A=255.
        assert_eq!(&mr.rgba[0..4], &[255, 180, 64, 255]);
    }
}
