//! Real cross-engine asset importer for legal exports (glTF/GLB, OBJ/MTL, PNG, JPG, TGA, BMP, HDR)
//! with Unity/Unreal PBR channel conversions, strict DRM refusal, and GPU upload adapters.

use aether_core::{
    decode_audio_bytes, AnimChannel, AnimationClip, ChannelValues, Interpolation, Joint,
    MorphTargetSet, MorphWeightTrack, NamedMorphTarget, Skeleton, SparseMorphDelta,
};
pub use aether_core::{AudioAsset, AudioFormat};
use aether_render::{
    Camera, IndexedMaterial, IndexedMesh, MaterialExtras, MeshInstance, PbrTextureSet, RgbaMap,
    TangentNormalMap, TemporalInstance, Vertex, MAX_INSTANCES,
};
use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use image::{
    codecs::{hdr::HdrDecoder, openexr::OpenExrDecoder, webp::WebPDecoder},
    ColorType, DynamicImage, ImageDecoder,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const DRM_SUFFIXES: &[&str] = &[
    ".uasset",
    ".umap",
    ".unitypackage",
    ".assetbundle",
    ".bundle",
    ".pak",
    ".ucas",
    ".utoc",
    ".dll",
    ".exe",
    ".so",
    ".dylib",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelConvention {
    Gltf,
    Unity,
    Unreal,
    Blender,
    Generic,
}

impl ChannelConvention {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.unwrap_or("gltf").trim().to_ascii_lowercase().as_str() {
            "unity" | "unity3d" => Self::Unity,
            "unreal" | "ue" | "ue4" | "ue5" => Self::Unreal,
            "blender" => Self::Blender,
            "generic" => Self::Generic,
            _ => Self::Gltf,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gltf => "gltf",
            Self::Unity => "unity",
            Self::Unreal => "unreal",
            Self::Blender => "blender",
            Self::Generic => "generic",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImportOptions {
    pub convention: ChannelConvention,
    pub flip_normal_y: bool,
    pub normalize_extent: Option<f32>,
    pub scale: f32,
    pub max_texture_dim: u32,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            convention: ChannelConvention::Gltf,
            flip_normal_y: false,
            normalize_extent: None,
            scale: 1.0,
            max_texture_dim: 2048,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone)]
pub struct ImportedPart {
    pub name: String,
    pub mesh: IndexedMesh,
    pub texcoords: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub base_color: Option<usize>,
    pub metallic_roughness: Option<usize>,
    pub emissive: Option<usize>,
    pub normal: Option<usize>,
    pub occlusion: Option<usize>,
    pub normal_scale: f32,
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    pub alpha_blend: bool,
    pub base_color_factor: [f32; 3],
    pub metallic_factor: f32,
    pub roughness_factor: f32,
    /// Optional per-vertex glTF skinning joint indices (`JOINTS_0`).
    pub skin_joints: Vec<[u16; 4]>,
    /// Optional per-vertex glTF skinning bone weights (`WEIGHTS_0`).
    pub skin_weights: Vec<[f32; 4]>,
    /// Mesh-local bind-pose vertices (positions + normals before node `world` transform) for exact glTF 2.0 skinning.
    pub bind_vertices: Vec<Vertex>,
    /// Optional raw glTF/asset node name (used for exact collider suffix matching).
    pub node_name: Option<String>,
    /// Optional raw glTF/asset mesh name (used for exact collider suffix matching).
    pub mesh_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImportedJoint {
    pub name: String,
    pub parent: Option<usize>,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub inverse_bind_matrix: [[f32; 4]; 4],
}

/// Imported per-primitive morph targets (blend shapes) in mesh-local bind space.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedMorphTargets {
    pub mesh_index: usize,
    pub primitive_index: usize,
    pub node_index: Option<usize>,
    pub mesh_name: Option<String>,
    pub target_set: MorphTargetSet,
}

#[derive(Clone)]
pub struct ImportedScene {
    pub source_path: String,
    pub format: String,
    pub convention: ChannelConvention,
    pub images: Vec<DecodedImage>,
    pub parts: Vec<ImportedPart>,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub total_vertices: usize,
    pub total_triangles: usize,
    pub conversions_applied: Vec<String>,
    pub skeleton_joints: Vec<ImportedJoint>,
    pub animations: Vec<AnimationClip>,
    pub morph_target_count: usize,
    pub morph_target_names: Vec<String>,
    pub morph_target_sets: Vec<ImportedMorphTargets>,
}

impl std::fmt::Debug for ImportedScene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportedScene")
            .field("source_path", &self.source_path)
            .field("format", &self.format)
            .field("parts", &self.parts.len())
            .field("triangles", &self.total_triangles)
            .finish()
    }
}

impl ImportedScene {
    /// Suggest an automatic camera framing looking cleanly across the imported geometry.
    pub fn suggested_camera(&self) -> Camera {
        let min = Vec3::from_array(self.bounds_min);
        let max = Vec3::from_array(self.bounds_max);
        let center = (min + max) * 0.5;
        let extent = (max - min).max(Vec3::splat(0.5));
        let radius = extent.length() * 0.5;
        // Interior architectural scenes (like Sponza) frame nicely inside the atrium;
        // exterior props frame from an elevated 3/4 diagonal.
        let is_interior = extent.x > 12.0 && extent.z > 8.0 && extent.y < extent.x;
        let (eye, target) = if is_interior {
            (
                Vec3::new(min.x + extent.x * 0.16, min.y + extent.y * 0.22, center.z),
                Vec3::new(max.x - extent.x * 0.18, min.y + extent.y * 0.30, center.z),
            )
        } else {
            (
                center + Vec3::new(radius * 1.45, radius * 0.65, radius * 1.65),
                center,
            )
        };
        Camera {
            eye: eye.to_array(),
            target: target.to_array(),
            up: Vec3::Y.to_array(),
            fovy_deg: 55.0,
            znear: (radius * 0.005).max(0.05),
            zfar: (radius * 24.0).max(400.0),
        }
    }

    /// Borrow GPU upload slices (`IndexedMesh` + `IndexedMaterial`) matching `Renderer::set_indexed_materials`.
    pub fn gpu_materials(&self) -> (Vec<IndexedMesh>, Vec<Option<IndexedMaterial<'_>>>, Vec<TemporalInstance>) {
        let mut meshes = Vec::with_capacity(self.parts.len());
        let mut materials = Vec::with_capacity(self.parts.len());
        let mut instances = Vec::with_capacity(self.parts.len());
        for (idx, part) in self.parts.iter().enumerate() {
            meshes.push(part.mesh.clone());
            let map = |slot: Option<usize>| {
                slot.and_then(|id| self.images.get(id)).map(|img| RgbaMap {
                    width: img.width,
                    height: img.height,
                    rgba: &img.rgba,
                })
            };
            let tex = PbrTextureSet {
                texcoords: &part.texcoords,
                base_color: map(part.base_color),
                metallic_roughness: map(part.metallic_roughness),
                emissive: map(part.emissive),
            };
            let normal_map = map(part.normal).map(|img| TangentNormalMap {
                map: img,
                scale: part.normal_scale,
                tangents: &part.tangents,
            });
            materials.push(Some(IndexedMaterial {
                textures: tex,
                normal_map,
                alpha_cutoff: part.alpha_cutoff,
                double_sided: part.double_sided,
                alpha_blend: part.alpha_blend,
            }));
            instances.push(TemporalInstance {
                id: (idx + 1) as u64,
                mesh: MeshInstance {
                    position: [0.0, 0.0, 0.0],
                    scale: 1.0,
                    yaw: 0.0,
                    albedo: [1.0, 1.0, 1.0],
                    metallic: 0.0,
                    roughness: 1.0,
                },
            });
        }
        (meshes, materials, instances)
    }

    /// Build an `aether_core::Skeleton` ready for real-time `AnimationClip` sampling and CPU/GPU skinning.
    pub fn to_skeleton(&self) -> Skeleton {
        let mut joints = Vec::with_capacity(self.skeleton_joints.len());
        let mut inverse_bind_matrices = Vec::with_capacity(self.skeleton_joints.len());
        for j in &self.skeleton_joints {
            joints.push(Joint {
                name: j.name.clone(),
                parent: j.parent,
                rest_translation: Vec3::from_array(j.translation),
                rest_rotation: Quat::from_xyzw(
                    j.rotation[0],
                    j.rotation[1],
                    j.rotation[2],
                    j.rotation[3],
                )
                .normalize(),
                rest_scale: Vec3::from_array(j.scale),
            });
            inverse_bind_matrices.push(Mat4::from_cols_array_2d(&j.inverse_bind_matrix));
        }
        Skeleton {
            joints,
            inverse_bind_matrices,
        }
    }

    /// Infer physically based `MaterialExtras` (human SSS skin, Marschner hair, wet clearcoat eyes, water)
    /// from an imported part/material name so photoreal humans render realistically out of the box.
    pub fn infer_material_extras(part_name: &str) -> MaterialExtras {
        let lower = part_name.to_ascii_lowercase();
        if lower.contains("hair")
            || lower.contains("beard")
            || lower.contains("eyebrow")
            || lower.contains("eyelash")
            || lower.contains("ponytail")
        {
            return MaterialExtras::strand_hair();
        }
        if lower.contains("eye")
            || lower.contains("cornea")
            || lower.contains("lens")
            || lower.contains("visor")
            || lower.contains("glass")
        {
            return MaterialExtras {
                ior: 1.40,
                clearcoat: 0.90,
                clearcoat_roughness: 0.03,
                ..MaterialExtras::default()
            };
        }
        if lower.contains("skin")
            || lower.contains("flesh")
            || lower.contains("human_skin")
            || lower.contains("leeperry")
        {
            return MaterialExtras::skin();
        }
        if lower.contains("water") || lower.contains("puddle") {
            return MaterialExtras::water();
        }
        MaterialExtras::default()
    }

    /// Return the first imported [`MorphTargetSet`] in the scene, if any.
    pub fn primary_morph_targets(&self) -> Option<&MorphTargetSet> {
        self.morph_target_sets.first().map(|m| &m.target_set)
    }

    /// Look up the imported [`MorphTargetSet`] for a specific glTF `(mesh_index, primitive_index)`.
    pub fn morph_targets_for_mesh(
        &self,
        mesh_index: usize,
        primitive_index: usize,
    ) -> Option<&MorphTargetSet> {
        self.morph_target_sets
            .iter()
            .find(|m| m.mesh_index == mesh_index && m.primitive_index == primitive_index)
            .map(|m| &m.target_set)
    }

    pub fn summary_json(&self) -> Value {
        let morph_weight_tracks: usize = self
            .animations
            .iter()
            .map(|clip| clip.morph_tracks.len())
            .sum();
        json!({
            "ok": true,
            "source_path": self.source_path,
            "format": self.format,
            "convention": self.convention.as_str(),
            "parts": self.parts.len(),
            "images": self.images.len(),
            "vertices": self.total_vertices,
            "triangles": self.total_triangles,
            "bounds_min": self.bounds_min,
            "bounds_max": self.bounds_max,
            "conversions_applied": self.conversions_applied,
            "skeleton_joints": self.skeleton_joints.len(),
            "animations": self.animations.len(),
            "morph_target_count": self.morph_target_count,
            "morph_target_names": self.morph_target_names,
            "morph_target_sets": self.morph_target_sets.len(),
            "morph_weight_tracks": morph_weight_tracks,
        })
    }
}

/// Return an official-export refusal message if a path targets DRM/compiled engine binaries.
pub fn check_drm_path(path: &Path) -> Result<(), String> {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    for suffix in DRM_SUFFIXES {
        if lower.ends_with(suffix) {
            return Err(format!(
                "refused encrypted/editor-native package '{}' ({suffix}); Aether never cracks or unpacks DRM bundles — export legally as glTF/GLB/OBJ/FBX + PNG/JPG/TGA/HDR from Unity/Unreal/Godot first",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Convert Unity `MetallicSmoothness` (`R=Metallic, A=Smoothness`) in-place to glTF (`G=Roughness, B=Metallic`).
pub fn convert_unity_metallic_smoothness(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        let metallic = px[0];
        let roughness = 255u8.saturating_sub(px[3]);
        px[0] = 255;
        px[1] = roughness;
        px[2] = metallic;
        px[3] = 255;
    }
}

/// Flip normal-map green channel (`G = 255 - G`) to convert DirectX (`-Y`) tangent normals to OpenGL (`+Y`).
pub fn flip_normal_green(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        px[1] = 255u8.saturating_sub(px[1]);
    }
}

/// Apply engine-specific PBR channel conversions to indexed decoded images.
fn apply_channel_conventions(
    images: &mut [DecodedImage],
    parts: &[ImportedPart],
    options: &ImportOptions,
) -> Vec<String> {
    let mut notes = Vec::new();
    let flip_normals = options.flip_normal_y || options.convention == ChannelConvention::Unreal;
    if options.convention == ChannelConvention::Unity {
        let mut touched = vec![false; images.len()];
        for part in parts {
            if let Some(id) = part.metallic_roughness {
                if !touched[id] {
                    touched[id] = true;
                    convert_unity_metallic_smoothness(&mut images[id].rgba);
                }
            }
        }
        if touched.iter().any(|&v| v) {
            notes.push("unity_metallic_smoothness_to_gltf_roughness_metallic".into());
        }
    }
    if flip_normals {
        let mut touched = vec![false; images.len()];
        for part in parts {
            if let Some(id) = part.normal {
                if !touched[id] {
                    touched[id] = true;
                    flip_normal_green(&mut images[id].rgba);
                }
            }
        }
        if touched.iter().any(|&v| v) {
            notes.push("directx_normal_y_flipped_to_opengl".into());
        }
    }
    notes
}

pub fn is_audio_extension(ext: &str) -> bool {
    matches!(
        ext.trim().trim_start_matches('.').to_ascii_lowercase().as_str(),
        "wav" | "flac" | "ogg" | "opus"
    )
}

pub fn decode_audio_file(path: &Path) -> Result<(AudioAsset, Vec<u8>), String> {
    check_drm_path(path)?;
    if !path.exists() {
        return Err(format!("audio file not found: {}", path.display()));
    }
    if !path.is_file() {
        return Err(format!("audio path is not a file: {}", path.display()));
    }
    let bytes = fs::read(path).map_err(|e| format!("read audio {}: {e}", path.display()))?;
    if bytes.is_empty() {
        return Err(format!(
            "empty audio file (zero bytes): {}",
            path.display()
        ));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("audio");
    let mut asset = decode_audio_bytes(&bytes, Some(&ext), stem)?;
    asset.source_path = path.display().to_string();
    Ok((asset, bytes))
}

pub fn import_asset(path: &Path, options: &ImportOptions) -> Result<ImportedScene, String> {
    check_drm_path(path)?;
    if !path.exists() {
        return Err(format!("asset path does not exist: {}", path.display()));
    }
    if path.is_dir() {
        return import_pack_directory(path, options).map(|(_, scene)| scene);
    }
    let prepared = import_presets::bind_stored(path, options)?;
    if let Some(message) = prepared.error_message() {
        return Err(message);
    }
    let options = &prepared.options;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let mut scene = match ext.as_str() {
        "gltf" | "glb" => load_gltf_or_glb(path, options),
        "obj" => load_obj_with_mtl(path, options),
        "fbx" => {
            let mut prefix = [0u8; 20];
            let is_binary_fbx = fs::File::open(path)
                .and_then(|mut f| {
                    use std::io::Read as _;
                    let n = f.read(&mut prefix)?;
                    Ok(prefix[..n].starts_with(b"Kaydara FBX Binary"))
                })
                .unwrap_or(false);
            if is_binary_fbx {
                match fbx_binary::load(path, options) {
                    Ok(scene) => Ok(scene),
                    Err(fbx_binary::LoadError::Unsupported) => transcode_via_blender(path, "fbx", options),
                    Err(fbx_binary::LoadError::Failed(message)) => Err(message),
                }
            } else {
                load_fbx_ascii(path, options)
            }
        }
        "usd" | "usda" | "usdc" => transcode_via_blender(path, "usd", options),
        "stl" => load_stl(path, options),
        "ply" => load_ply(path, options),
        "map" => load_trenchbroom_map(path, options),
        "ldtk" => load_ldtk_json(path, options),
        "tmj" => load_tiled_tmj(path, options),
        "tmx" => load_tiled_tmx(path, options),
        "wav" | "flac" | "ogg" | "opus" => {
            let (asset, _) = decode_audio_file(path)?;
            Ok(ImportedScene {
                source_path: path.display().to_string(),
                format: asset.format.as_str().to_string(),
                convention: options.convention,
                images: Vec::new(),
                parts: Vec::new(),
                bounds_min: [0.0; 3],
                bounds_max: [0.0; 3],
                total_vertices: 0,
                total_triangles: 0,
                conversions_applied: vec![format!(
                    "audio_decoded:{}:{}:{}ch:{}frames",
                    asset.format.as_str(),
                    asset.sample_rate,
                    asset.channels,
                    asset.frame_count()
                )],
                skeleton_joints: Vec::new(),
                animations: Vec::new(),
                morph_target_count: 0,
                morph_target_names: Vec::new(),
                morph_target_sets: Vec::new(),
            })
        }
        _ => Err(format!(
            "unsupported extension '.{ext}' for {}; supported legal exports: .gltf, .glb, .obj, .fbx, .usd/.usda/.usdc, .stl, .ply, .map, .ldtk, .tmj, .tmx, .wav, .flac, .ogg, .opus (or pass a pack directory)",
            path.display()
        )),
    }?;
    import_presets::apply_up_axis(&mut scene, prepared.up_axis);
    Ok(scene)
}

// Typed diagnostics live in `diag`. `import_asset` stays a string Result so existing callers do not change.
mod diag;
mod fbx_binary;
pub use diag::{classify_import_error, import_asset_diag, Diagnostic, Report, Severity};
mod import_presets;
pub use import_presets::{reimport_asset, reimport_asset_with, ImportRequest, ReimportResult};

pub fn import_pack_directory(
    root: &Path,
    options: &ImportOptions,
) -> Result<(Value, ImportedScene), String> {
    if !root.is_dir() {
        return Err(format!("pack directory not found: {}", root.display()));
    }
    let mut meshes = Vec::new();
    let mut textures = Vec::new();
    let mut audio_files = Vec::new();
    let mut drm_found = Vec::new();
    collect_files_recursive(
        root,
        0,
        &mut meshes,
        &mut textures,
        &mut audio_files,
        &mut drm_found,
    )?;
    if let Some(first_drm) = drm_found.first() {
        check_drm_path(first_drm)?;
    }

    if let Some(primary) = choose_primary_mesh(&meshes) {
        let scene = import_asset(&primary, options)?;
        let report = json!({
            "ok": true,
            "pack_root": root.display().to_string(),
            "convention": options.convention.as_str(),
            "discovered_meshes": meshes.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "discovered_textures": textures.len(),
            "discovered_audio": audio_files.len(),
            "primary_mesh": primary.display().to_string(),
            "imported": scene.summary_json(),
        });
        return Ok((report, scene));
    }

    // Texture-only legal pack: synthesize a subdivided unit sphere UV showcase with discovered PBR maps.
    if textures.is_empty() {
        return Err(format!(
            "no legal meshes (.gltf/.glb/.obj) or textures (.png/.jpg/.tga/.bmp/.hdr) found in {}",
            root.display()
        ));
    }

    let mut base_path = None;
    let mut normal_path = None;
    let mut mr_path = None;
    let mut emissive_path = None;
    for tex in &textures {
        let stem = tex
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if base_path.is_none()
            && (stem.contains("albedo") || stem.contains("basecolor") || stem.contains("base_color") || stem.contains("diffuse") || stem.ends_with("_bc") || stem.ends_with("_d"))
        {
            base_path = Some(tex.clone());
        } else if normal_path.is_none()
            && (stem.contains("normal") || stem.ends_with("_n") || stem.ends_with("_nrm"))
        {
            normal_path = Some(tex.clone());
        } else if mr_path.is_none()
            && (stem.contains("orm") || stem.contains("metallic") || stem.contains("roughness") || stem.contains("mrao") || stem.contains("arm"))
        {
            mr_path = Some(tex.clone());
        } else if emissive_path.is_none() && stem.contains("emiss") {
            emissive_path = Some(tex.clone());
        }
    }
    if base_path.is_none() {
        base_path = Some(textures[0].clone());
    }

    let prepared = import_presets::bind_stored(root, options)?;
    if let Some(message) = prepared.error_message() {
        return Err(message);
    }
    let options = &prepared.options;
    let mut to_decode = Vec::new();
    let mut slot_map = [None, None, None, None];
    for (slot_idx, candidate) in [base_path, mr_path, emissive_path, normal_path]
        .into_iter()
        .enumerate()
    {
        if let Some(p) = candidate {
            slot_map[slot_idx] = Some(to_decode.len());
            to_decode.push(PendingImage::File(p));
        }
    }
    let mut images = decode_images_batch(&to_decode, options.max_texture_dim)?;
    let (mesh, texcoords, tangents) = build_uv_sphere(32, 16, 1.0);
    let mut part = ImportedPart {
        name: "pack_material_sphere".into(),
        mesh,
        texcoords,
        tangents,
        base_color: slot_map[0],
        metallic_roughness: slot_map[1],
        emissive: slot_map[2],
        normal: slot_map[3],
        occlusion: None,
        normal_scale: 1.0,
        alpha_cutoff: 0.0,
        double_sided: false,
        alpha_blend: false,
        base_color_factor: [1.0; 3],
        metallic_factor: 0.0,
        roughness_factor: 0.85,
        skin_joints: Vec::new(),
        skin_weights: Vec::new(),
        bind_vertices: Vec::new(),
        node_name: None,
        mesh_name: None,
    };
    let conversions_applied = apply_channel_conventions(&mut images, &[part.clone()], options);
    normalize_or_scale_parts(&mut [&mut part], options);
    let (bounds_min, bounds_max, total_vertices, total_triangles) = compute_scene_stats(&[part.clone()]);
    let mut scene = ImportedScene {
        source_path: root.display().to_string(),
        format: "pbr_texture_pack".into(),
        convention: options.convention,
        images,
        parts: vec![part],
        bounds_min,
        bounds_max,
        total_vertices,
        total_triangles,
        conversions_applied,
        skeleton_joints: Vec::new(),
        animations: Vec::new(),
        morph_target_count: 0,
        morph_target_names: Vec::new(),
        morph_target_sets: Vec::new(),
    };
    import_presets::apply_up_axis(&mut scene, prepared.up_axis);
    let report = json!({
        "ok": true,
        "pack_root": root.display().to_string(),
        "convention": options.convention.as_str(),
        "discovered_meshes": [],
        "discovered_textures": textures.len(),
        "imported": scene.summary_json(),
    });
    Ok((report, scene))
}

fn choose_primary_mesh(meshes: &[PathBuf]) -> Option<PathBuf> {
    let rank = |p: &Path| match p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "glb" => 0,
        "gltf" => 1,
        "obj" => 2,
        "fbx" => 3,
        "ply" => 4,
        "stl" => 5,
        _ => 6,
    };
    let mut sorted = meshes.to_vec();
    sorted.sort_by_key(|p| {
        let len = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        (rank(p), std::cmp::Reverse(len))
    });
    sorted.into_iter().next()
}

fn collect_files_recursive(
    dir: &Path,
    depth: usize,
    meshes: &mut Vec<PathBuf>,
    textures: &mut Vec<PathBuf>,
    audio_files: &mut Vec<PathBuf>,
    drm_found: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if depth > 6 {
        return Ok(());
    }
    let entries = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files_recursive(&path, depth + 1, meshes, textures, audio_files, drm_found)?;
            continue;
        }
        let lower = path.to_string_lossy().to_ascii_lowercase();
        if DRM_SUFFIXES.iter().any(|s| lower.ends_with(s)) {
            drm_found.push(path);
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        match ext.as_str() {
            "gltf" | "glb" | "obj" | "fbx" | "stl" | "ply" | "usd" | "usda" | "usdc" => {
                meshes.push(path)
            }
            "png" | "jpg" | "jpeg" | "tga" | "bmp" | "hdr" | "webp" | "exr" | "ktx2" | "basis" => {
                textures.push(path)
            }
            "wav" | "flac" | "ogg" | "opus" => audio_files.push(path),
            _ => {}
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// glTF 2.0 / GLB Validation, EXT_meshopt_compression, & Blender FBX/USD Transcode
// ---------------------------------------------------------------------------

fn find_gltf_validator_bin() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("AETHER_GLTF_VALIDATOR") {
        let p = PathBuf::from(explicit.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let names = if cfg!(windows) {
        &[
            "gltf_validator.exe",
            "glTF-Validator.exe",
            "gltf-validator.exe",
        ][..]
    } else {
        &["gltf_validator", "glTF-Validator", "gltf-validator"][..]
    };
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    for rel in [
        "../../../.tools/bin/gltf_validator.exe",
        "../../.tools/bin/gltf_validator.exe",
        "../../../.tools/bin/gltf_validator",
        "../../.tools/bin/gltf_validator",
    ] {
        let cand = manifest_dir.join(rel);
        if cand.is_file() {
            return Some(cand);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors().take(5) {
            for name in names {
                let cand = anc.join(".tools").join("bin").join(name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    None
}

fn find_blender_bin() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("BLENDER_BIN") {
        let p = PathBuf::from(explicit.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let win_default = Path::new(r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe");
    if win_default.is_file() {
        return Some(win_default.to_path_buf());
    }
    let exe_name = if cfg!(windows) { "blender.exe" } else { "blender" };
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(exe_name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn find_blender_export_script() -> Option<PathBuf> {
    if let Ok(root) = std::env::var("AETHER_ENGINE_ROOT") {
        let cand = Path::new(root.trim())
            .join("scripts")
            .join("blender_export_headless.py");
        if cand.is_file() {
            return Some(cand);
        }
    }
    let manifest_rel = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/blender_export_headless.py");
    if manifest_rel.is_file() {
        return Some(manifest_rel);
    }
    if let Ok(cwd) = std::env::current_dir() {
        for anc in cwd.ancestors().take(5) {
            let cand = anc.join("scripts").join("blender_export_headless.py");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors().take(5) {
            let cand = anc.join("scripts").join("blender_export_headless.py");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn transcode_via_blender(
    src: &Path,
    mode: &str,
    options: &ImportOptions,
) -> Result<ImportedScene, String> {
    let raw_head = fs::read(src).map_err(|e| format!("read {mode} '{}': {e}", src.display()))?;
    if raw_head.is_empty() {
        return Err(format!(
            "invalid {mode} file '{}': file is empty (0 bytes)",
            src.display()
        ));
    }
    let Some(blender) = find_blender_bin() else {
        return Err(format!(
            "Blender binary not found to transcode {mode} '{}'; set BLENDER_BIN or export as glTF/GLB",
            src.display()
        ));
    };
    let Some(script) = find_blender_export_script() else {
        return Err(format!(
            "scripts/blender_export_headless.py not found for {mode} transcode of '{}'",
            src.display()
        ));
    };

    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_glb = std::env::temp_dir().join(format!(
        "aether_transcode_{}_{}_{}.glb",
        mode,
        std::process::id(),
        seq
    ));

    let out = Command::new(&blender)
        .args([
            "-b",
            "--factory-startup",
            "-noaudio",
            "--python",
            &script.to_string_lossy(),
            "--",
            "--mode",
            mode,
            "--in",
            &src.to_string_lossy(),
            "--out",
            &tmp_glb.to_string_lossy(),
        ])
        .output()
        .map_err(|e| format!("failed to launch Blender for {mode} transcode: {e}"))?;

    if !out.status.success() || !tmp_glb.is_file() {
        let _ = fs::remove_file(&tmp_glb);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        return Err(format!(
            "Blender {mode} export failed for '{}' (invalid/corrupt {mode}): {} {}",
            src.display(),
            stderr.trim(),
            stdout.trim()
        ));
    }

    let mut scene = load_gltf_or_glb(&tmp_glb, options);
    let _ = fs::remove_file(&tmp_glb);
    if let Ok(ref mut s) = scene {
        s.source_path = src.display().to_string();
        s.format = format!("{mode}_blender_transcode");
    }
    scene
}

fn parse_gltf_raw_json_checked(path: &Path, raw: &[u8]) -> Result<Value, String> {
    if raw.starts_with(b"glTF") {
        if raw.len() < 20 {
            return Err(format!(
                "invalid GLB '{}': truncated header ({} bytes)",
                path.display(),
                raw.len()
            ));
        }
        let chunk_len = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]) as usize;
        if &raw[16..20] != b"JSON" {
            return Err(format!(
                "invalid GLB '{}': first chunk is not JSON",
                path.display()
            ));
        }
        let end = 20usize
            .checked_add(chunk_len)
            .filter(|&e| e <= raw.len())
            .ok_or_else(|| {
                format!(
                    "invalid GLB '{}': JSON chunk length {chunk_len} exceeds file size {}",
                    path.display(),
                    raw.len()
                )
            })?;
        return serde_json::from_slice(&raw[20..end])
            .map_err(|e| format!("invalid GLB '{}' JSON chunk: {e}", path.display()));
    }
    serde_json::from_slice(raw).map_err(|e| format!("invalid glTF JSON '{}': {e}", path.display()))
}

fn check_gltf_index(path: &Path, label: &str, val: &Value, len: usize) -> Result<usize, String> {
    let Some(raw_idx) = val.as_u64() else {
        return Err(format!(
            "invalid glTF '{}': {label} must be a non-negative integer",
            path.display()
        ));
    };
    let Ok(idx) = usize::try_from(raw_idx) else {
        return Err(format!(
            "invalid glTF '{}': {label} index {raw_idx} out of bounds (len={len})",
            path.display()
        ));
    };
    if idx >= len {
        return Err(format!(
            "invalid glTF '{}': {label} index {idx} out of bounds (len={len})",
            path.display()
        ));
    }
    Ok(idx)
}

fn validate_gltf_raw_json_bounds(path: &Path, val: &Value) -> Result<(), String> {
    if !val.is_object() {
        return Err(format!(
            "invalid glTF '{}': root JSON value must be an object",
            path.display()
        ));
    }
    let scenes = val.get("scenes").and_then(Value::as_array);
    let scenes_len = scenes.map_or(0, Vec::len);
    let nodes = val.get("nodes").and_then(Value::as_array);
    let nodes_len = nodes.map_or(0, Vec::len);
    let meshes = val.get("meshes").and_then(Value::as_array);
    let meshes_len = meshes.map_or(0, Vec::len);
    if meshes_len == 0 {
        return Err(format!(
            "invalid glTF '{}': empty meshes array (no triangle meshes found)",
            path.display()
        ));
    }
    let materials = val.get("materials").and_then(Value::as_array);
    let materials_len = materials.map_or(0, Vec::len);
    let textures = val.get("textures").and_then(Value::as_array);
    let textures_len = textures.map_or(0, Vec::len);
    let images = val.get("images").and_then(Value::as_array);
    let images_len = images.map_or(0, Vec::len);
    let skins = val.get("skins").and_then(Value::as_array);
    let skins_len = skins.map_or(0, Vec::len);
    let accessors = val.get("accessors").and_then(Value::as_array);
    let accessors_len = accessors.map_or(0, Vec::len);
    let buffer_views = val.get("bufferViews").and_then(Value::as_array);
    let buffer_views_len = buffer_views.map_or(0, Vec::len);
    let buffers_arr = val.get("buffers").and_then(Value::as_array);
    let buffers_len = buffers_arr.map_or(0, Vec::len);
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    if let Some(buf_arr) = buffers_arr {
        for (bi, buf) in buf_arr.iter().enumerate() {
            if let Some(uri) = buf.get("uri").and_then(Value::as_str) {
                if !uri.trim().starts_with("data:") {
                    resolve_uri_path(base_dir, uri).map_err(|e| {
                        format!(
                            "invalid glTF '{}': buffer {bi} URI rejected: {e}",
                            path.display()
                        )
                    })?;
                }
            }
        }
    }

    if let Some(scene_val) = val.get("scene") {
        check_gltf_index(path, "scene", scene_val, scenes_len)?;
    }
    if let Some(scene_arr) = scenes {
        for (si, s) in scene_arr.iter().enumerate() {
            if let Some(scene_nodes) = s.get("nodes").and_then(Value::as_array) {
                for (ni, n) in scene_nodes.iter().enumerate() {
                    check_gltf_index(path, &format!("scene {si} node[{ni}]"), n, nodes_len)?;
                }
            }
        }
    }
    if let Some(node_arr) = nodes {
        for (ni, n) in node_arr.iter().enumerate() {
            if let Some(m_val) = n.get("mesh") {
                check_gltf_index(path, &format!("node {ni} mesh"), m_val, meshes_len)?;
            }
            if let Some(s_val) = n.get("skin") {
                check_gltf_index(path, &format!("node {ni} skin"), s_val, skins_len)?;
            }
            if let Some(children) = n.get("children").and_then(Value::as_array) {
                for (ci, child) in children.iter().enumerate() {
                    check_gltf_index(
                        path,
                        &format!("node {ni} child[{ci}]"),
                        child,
                        nodes_len,
                    )?;
                }
            }
        }
    }
    if let Some(acc_arr) = accessors {
        for (ai, acc) in acc_arr.iter().enumerate() {
            if let Some(bv_val) = acc.get("bufferView") {
                check_gltf_index(path, &format!("accessor {ai} bufferView"), bv_val, buffer_views_len)?;
            }
            if let Some(sparse) = acc.get("sparse") {
                if let Some(bv_val) = sparse.get("indices").and_then(|i| i.get("bufferView")) {
                    check_gltf_index(
                        path,
                        &format!("accessor {ai} sparse.indices.bufferView"),
                        bv_val,
                        buffer_views_len,
                    )?;
                }
                if let Some(bv_val) = sparse.get("values").and_then(|v| v.get("bufferView")) {
                    check_gltf_index(
                        path,
                        &format!("accessor {ai} sparse.values.bufferView"),
                        bv_val,
                        buffer_views_len,
                    )?;
                }
            }
        }
    }
    if let Some(bv_arr) = buffer_views {
        for (bi, bv) in bv_arr.iter().enumerate() {
            let meshopt_ext = bv
                .get("extensions")
                .and_then(|e| e.get("EXT_meshopt_compression"));
            if let Some(buf_val) = bv.get("buffer") {
                check_gltf_index(path, &format!("bufferView {bi} buffer"), buf_val, buffers_len)?;
            } else if meshopt_ext.is_none() && buffers_len == 0 {
                return Err(format!(
                    "invalid glTF '{}': bufferView {bi} buffer index 0 out of bounds (len=0)",
                    path.display()
                ));
            }
            if let Some(ext_buf) = meshopt_ext.and_then(|m| m.get("buffer")) {
                check_gltf_index(
                    path,
                    &format!("bufferView {bi} EXT_meshopt_compression.buffer"),
                    ext_buf,
                    buffers_len,
                )?;
            }
        }
    }
    if let Some(img_arr) = images {
        for (ii, img) in img_arr.iter().enumerate() {
            if let Some(bv_val) = img.get("bufferView") {
                check_gltf_index(
                    path,
                    &format!("image {ii} bufferView"),
                    bv_val,
                    buffer_views_len,
                )?;
            }
            if let Some(uri) = img.get("uri").and_then(Value::as_str) {
                if !uri.trim().starts_with("data:") {
                    resolve_uri_path(base_dir, uri).map_err(|e| {
                        format!(
                            "invalid glTF '{}': image {ii} URI rejected: {e}",
                            path.display()
                        )
                    })?;
                }
            }
        }
    }
    if let Some(tex_arr) = textures {
        for (ti, tex) in tex_arr.iter().enumerate() {
            if let Some(src_val) = tex.get("source") {
                check_gltf_index(path, &format!("texture {ti} source"), src_val, images_len)?;
            }
        }
    }
    if let Some(mat_arr) = materials {
        for (mi, mat) in mat_arr.iter().enumerate() {
            if let Some(pbr) = mat.get("pbrMetallicRoughness") {
                for key in ["baseColorTexture", "metallicRoughnessTexture"] {
                    if let Some(idx_val) = pbr.get(key).and_then(|t| t.get("index")) {
                        check_gltf_index(
                            path,
                            &format!("material {mi} {key}.index"),
                            idx_val,
                            textures_len,
                        )?;
                    }
                }
            }
            for key in ["normalTexture", "occlusionTexture", "emissiveTexture"] {
                if let Some(idx_val) = mat.get(key).and_then(|t| t.get("index")) {
                    check_gltf_index(
                        path,
                        &format!("material {mi} {key}.index"),
                        idx_val,
                        textures_len,
                    )?;
                }
            }
        }
    }
    if let Some(skin_arr) = skins {
        for (si, skin) in skin_arr.iter().enumerate() {
            if let Some(joints) = skin.get("joints").and_then(Value::as_array) {
                for (ji, joint) in joints.iter().enumerate() {
                    check_gltf_index(
                        path,
                        &format!("skin {si} joint[{ji}]"),
                        joint,
                        nodes_len,
                    )?;
                }
            }
            if let Some(ibm_val) = skin.get("inverseBindMatrices") {
                check_gltf_index(
                    path,
                    &format!("skin {si} inverseBindMatrices"),
                    ibm_val,
                    accessors_len,
                )?;
            }
            if let Some(skel_val) = skin.get("skeleton") {
                check_gltf_index(path, &format!("skin {si} skeleton"), skel_val, nodes_len)?;
            }
        }
    }
    if let Some(anim_arr) = val.get("animations").and_then(Value::as_array) {
        for (ai, anim) in anim_arr.iter().enumerate() {
            let samplers = anim.get("samplers").and_then(Value::as_array);
            let samplers_len = samplers.map_or(0, Vec::len);
            if let Some(sampler_arr) = samplers {
                for (si, sampler) in sampler_arr.iter().enumerate() {
                    if let Some(in_val) = sampler.get("input") {
                        check_gltf_index(
                            path,
                            &format!("animation {ai} sampler {si} input"),
                            in_val,
                            accessors_len,
                        )?;
                    }
                    if let Some(out_val) = sampler.get("output") {
                        check_gltf_index(
                            path,
                            &format!("animation {ai} sampler {si} output"),
                            out_val,
                            accessors_len,
                        )?;
                    }
                }
            }
            if let Some(channel_arr) = anim.get("channels").and_then(Value::as_array) {
                for (ci, ch) in channel_arr.iter().enumerate() {
                    if let Some(samp_val) = ch.get("sampler") {
                        check_gltf_index(
                            path,
                            &format!("animation {ai} channel {ci} sampler"),
                            samp_val,
                            samplers_len,
                        )?;
                    }
                    if let Some(node_val) = ch.get("target").and_then(|t| t.get("node")) {
                        check_gltf_index(
                            path,
                            &format!("animation {ai} channel {ci} target.node"),
                            node_val,
                            nodes_len,
                        )?;
                    }
                }
            }
        }
    }

    let mut has_pos = false;
    if let Some(m_arr) = meshes {
        for (mi, m) in m_arr.iter().enumerate() {
            if let Some(prims) = m.get("primitives").and_then(Value::as_array) {
                for (pi, p) in prims.iter().enumerate() {
                    if let Some(attrs) = p.get("attributes").and_then(Value::as_object) {
                        for (attr_name, attr_val) in attrs {
                            check_gltf_index(
                                path,
                                &format!("mesh {mi} primitive {pi} attribute {attr_name} accessor"),
                                attr_val,
                                accessors_len,
                            )?;
                            if attr_name == "POSITION" {
                                has_pos = true;
                            }
                        }
                    }
                    if let Some(idx_val) = p.get("indices") {
                        check_gltf_index(
                            path,
                            &format!("mesh {mi} primitive {pi} indices accessor"),
                            idx_val,
                            accessors_len,
                        )?;
                    }
                    if let Some(mat_val) = p.get("material") {
                        check_gltf_index(
                            path,
                            &format!("mesh {mi} primitive {pi} material"),
                            mat_val,
                            materials_len,
                        )?;
                    }
                    if let Some(targets) = p.get("targets").and_then(Value::as_array) {
                        for (ti, target) in targets.iter().enumerate() {
                            if let Some(target_obj) = target.as_object() {
                                for (t_attr, t_val) in target_obj {
                                    check_gltf_index(
                                        path,
                                        &format!(
                                            "mesh {mi} primitive {pi} target {ti} attribute {t_attr} accessor"
                                        ),
                                        t_val,
                                        accessors_len,
                                    )?;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if !has_pos {
        return Err(format!(
            "invalid glTF '{}': no primitive with POSITION attribute",
            path.display()
        ));
    }
    Ok(())
}

/// Structurally validate a glTF/GLB asset (pure-Rust bounds + Khronos `gltf_validator` CLI gate).
pub fn validate_gltf_asset(path: &Path, raw: &[u8]) -> Result<(), String> {
    if raw.is_empty() {
        return Err(format!(
            "invalid empty glTF/GLB '{}' (0 bytes, no mesh data)",
            path.display()
        ));
    }
    let val = parse_gltf_raw_json_checked(path, raw)?;
    validate_gltf_raw_json_bounds(path, &val)?;

    let _doc = gltf::Gltf::from_slice(raw)
        .map_err(|e| format!("invalid glTF parse error '{}': {e}", path.display()))?;

    if let Some(validator_bin) = find_gltf_validator_bin() {
        if path.is_file() {
            if let Ok(output) = Command::new(&validator_bin)
                .args(["-o", &path.to_string_lossy()])
                .output()
            {
                let stdout = String::from_utf8_lossy(&output.stdout);
                if let Ok(report) = serde_json::from_str::<Value>(&stdout) {
                    let messages = report
                        .get("issues")
                        .and_then(|i| i.get("messages"))
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let fatal_errs: Vec<String> = messages
                        .iter()
                        .filter(|m| m.get("severity").and_then(Value::as_u64) == Some(0))
                        .filter(|m| {
                            let code = m.get("code").and_then(Value::as_str).unwrap_or("");
                            let ptr = m.get("pointer").and_then(Value::as_str).unwrap_or("");
                            let msg = m.get("message").and_then(Value::as_str).unwrap_or("");
                            let mentions_aether_mime = msg.contains("image/webp")
                                || msg.contains("image/x-exr")
                                || msg.contains("image/exr")
                                || msg.contains("image/ktx2")
                                || msg.contains("image/basis");
                            let is_aether_mime_err = mentions_aether_mime
                                && ((ptr.contains("/images/") && ptr.ends_with("/mimeType"))
                                    || code == "IMAGE_NON_ENABLED_MIME_TYPE"
                                    || code == "TEXTURE_INVALID_IMAGE_MIME_TYPE");
                            // Aether's glTF loader synthesizes zero UVs when TEXCOORD_0 is omitted.
                            let is_missing_uv = code == "MESH_PRIMITIVE_TOO_FEW_TEXCOORDS";
                            !(is_aether_mime_err || is_missing_uv)
                        })
                        .map(|m| {
                            let code = m.get("code").and_then(Value::as_str).unwrap_or("ERR");
                            let msg = m.get("message").and_then(Value::as_str).unwrap_or("");
                            format!("{code}: {msg}")
                        })
                        .collect();
                    if !fatal_errs.is_empty() {
                        return Err(format!(
                            "glTF-Validator rejected invalid glTF '{}': {}",
                            path.display(),
                            fatal_errs.join("; ")
                        ));
                    }
                } else if !output.status.success() {
                    return Err(format!(
                        "glTF-Validator rejected invalid glTF '{}': {}",
                        path.display(),
                        String::from_utf8_lossy(&output.stderr).trim()
                    ));
                }
            }
        }
    }
    Ok(())
}

fn decode_ext_meshopt_compression(
    raw_json: &mut Value,
    buffers: &mut Vec<Vec<u8>>,
) -> Result<(), String> {
    const MAX_DECODED_MESHOPT_BYTES: usize = 256 * 1024 * 1024; // 256 MiB hard cap
    const MAX_MESHOPT_EXPANSION_RATIO: usize = 1024;
    const MIN_MESHOPT_EXPANSION_BUDGET: usize = 1024 * 1024; // 1 MiB

    let Some(bvs) = raw_json.get_mut("bufferViews").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    let mut new_bufs: Vec<Vec<u8>> = Vec::new();
    let base_buf_idx = buffers.len();
    let mut total_decoded_bytes = 0usize;

    for bv in bvs.iter_mut() {
        let Some(ext_val) = bv
            .get("extensions")
            .and_then(|e| e.get("EXT_meshopt_compression"))
            .cloned()
        else {
            continue;
        };
        let src_buf_idx_u64 = ext_val
            .get("buffer")
            .and_then(Value::as_u64)
            .ok_or("EXT_meshopt_compression missing buffer")?;
        let src_buf_idx = usize::try_from(src_buf_idx_u64)
            .map_err(|_| "EXT_meshopt_compression buffer index overflows usize")?;
        let byte_offset_u64 = ext_val
            .get("byteOffset")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let byte_offset = usize::try_from(byte_offset_u64)
            .map_err(|_| "EXT_meshopt_compression byteOffset overflows usize")?;
        let byte_length_u64 = ext_val
            .get("byteLength")
            .and_then(Value::as_u64)
            .ok_or("EXT_meshopt_compression missing byteLength")?;
        let byte_length = usize::try_from(byte_length_u64)
            .map_err(|_| "EXT_meshopt_compression byteLength overflows usize")?;
        let byte_stride_u64 = ext_val
            .get("byteStride")
            .and_then(Value::as_u64)
            .ok_or("EXT_meshopt_compression missing byteStride")?;
        let byte_stride = usize::try_from(byte_stride_u64)
            .map_err(|_| "EXT_meshopt_compression byteStride overflows usize")?;
        let count_u64 = ext_val
            .get("count")
            .and_then(Value::as_u64)
            .ok_or("EXT_meshopt_compression missing count")?;
        let count = usize::try_from(count_u64)
            .map_err(|_| "EXT_meshopt_compression count overflows usize")?;
        let mode = ext_val
            .get("mode")
            .and_then(Value::as_str)
            .ok_or("EXT_meshopt_compression missing mode")?;
        let filter = ext_val
            .get("filter")
            .and_then(Value::as_str)
            .unwrap_or("NONE");

        if count == 0 {
            return Err("EXT_meshopt_compression count must be > 0".into());
        }
        match mode {
            "ATTRIBUTES" => {
                if byte_stride == 0 || byte_stride > 256 || !byte_stride.is_multiple_of(4) {
                    return Err(format!(
                        "EXT_meshopt_compression ATTRIBUTES invalid byteStride {byte_stride} (expected 4..=256 and multiple of 4)"
                    ));
                }
            }
            "TRIANGLES" => {
                if !matches!(byte_stride, 2 | 4) {
                    return Err(format!(
                        "EXT_meshopt_compression TRIANGLES invalid byteStride {byte_stride} (expected 2 or 4)"
                    ));
                }
                if !count.is_multiple_of(3) {
                    return Err(format!(
                        "EXT_meshopt_compression TRIANGLES count {count} must be a multiple of 3"
                    ));
                }
            }
            "INDICES" => {
                if !matches!(byte_stride, 2 | 4) {
                    return Err(format!(
                        "EXT_meshopt_compression INDICES invalid byteStride {byte_stride} (expected 2 or 4)"
                    ));
                }
            }
            other => {
                return Err(format!(
                    "unsupported EXT_meshopt_compression mode '{other}'"
                ));
            }
        }

        let src_buf = buffers
            .get(src_buf_idx)
            .ok_or("EXT_meshopt_compression buffer index out of bounds")?;
        let end = byte_offset
            .checked_add(byte_length)
            .ok_or("EXT_meshopt_compression offset overflow")?;
        let encoded = src_buf
            .get(byte_offset..end)
            .ok_or("EXT_meshopt_compression slice out of bounds")?;
        if encoded.is_empty() {
            return Err("EXT_meshopt_compression encoded slice must be non-empty".into());
        }

        let decoded_len = count
            .checked_mul(byte_stride)
            .ok_or("EXT_meshopt_compression output size overflow")?;
        if decoded_len > MAX_DECODED_MESHOPT_BYTES {
            return Err(format!(
                "EXT_meshopt_compression decoded size {decoded_len} exceeds cap {MAX_DECODED_MESHOPT_BYTES}"
            ));
        }
        let max_ratio_bytes = encoded
            .len()
            .saturating_mul(MAX_MESHOPT_EXPANSION_RATIO)
            .max(MIN_MESHOPT_EXPANSION_BUDGET);
        if decoded_len > max_ratio_bytes {
            return Err(format!(
                "EXT_meshopt_compression decoded size {decoded_len} exceeds expansion bound {max_ratio_bytes} for {} encoded bytes",
                encoded.len()
            ));
        }
        total_decoded_bytes = total_decoded_bytes
            .checked_add(decoded_len)
            .ok_or("EXT_meshopt_compression total decoded size overflow")?;
        if total_decoded_bytes > MAX_DECODED_MESHOPT_BYTES {
            return Err(format!(
                "EXT_meshopt_compression cumulative decoded size {total_decoded_bytes} exceeds cap {MAX_DECODED_MESHOPT_BYTES}"
            ));
        }

        let mut decoded = vec![0u8; decoded_len];

        let rc = match mode {
            "ATTRIBUTES" => unsafe {
                meshopt::ffi::meshopt_decodeVertexBuffer(
                    decoded.as_mut_ptr().cast(),
                    count,
                    byte_stride,
                    encoded.as_ptr(),
                    encoded.len(),
                )
            },
            "TRIANGLES" => unsafe {
                meshopt::ffi::meshopt_decodeIndexBuffer(
                    decoded.as_mut_ptr().cast(),
                    count,
                    byte_stride,
                    encoded.as_ptr(),
                    encoded.len(),
                )
            },
            "INDICES" => unsafe {
                meshopt::ffi::meshopt_decodeIndexSequence(
                    decoded.as_mut_ptr().cast(),
                    count,
                    byte_stride,
                    encoded.as_ptr(),
                    encoded.len(),
                )
            },
            other => {
                return Err(format!(
                    "unsupported EXT_meshopt_compression mode '{other}'"
                ));
            }
        };
        if rc != 0 {
            return Err(format!(
                "EXT_meshopt_compression decode failed with code {rc} (mode={mode})"
            ));
        }

        match filter {
            "OCTAHEDRAL" if matches!(byte_stride, 4 | 8) => unsafe {
                meshopt::ffi::meshopt_decodeFilterOct(
                    decoded.as_mut_ptr().cast(),
                    count,
                    byte_stride,
                );
            },
            "QUATERNION" if byte_stride == 8 => unsafe {
                meshopt::ffi::meshopt_decodeFilterQuat(
                    decoded.as_mut_ptr().cast(),
                    count,
                    byte_stride,
                );
            },
            "EXPONENTIAL" if byte_stride.is_multiple_of(4) && byte_stride > 0 => unsafe {
                meshopt::ffi::meshopt_decodeFilterExp(
                    decoded.as_mut_ptr().cast(),
                    count,
                    byte_stride,
                );
            },
            _ => {}
        }

        let new_idx = base_buf_idx + new_bufs.len();
        new_bufs.push(decoded);
        if let Some(obj) = bv.as_object_mut() {
            obj.insert("buffer".into(), json!(new_idx));
            obj.insert("byteOffset".into(), json!(0));
            obj.insert("byteLength".into(), json!(decoded_len));
            obj.remove("extensions");
        }
    }

    if !new_bufs.is_empty() {
        let new_buf_metas: Vec<Value> = new_bufs
            .iter()
            .map(|b| json!({ "byteLength": b.len() }))
            .collect();
        buffers.extend(new_bufs);
        if let Some(arr) = raw_json.get_mut("buffers").and_then(Value::as_array_mut) {
            arr.extend(new_buf_metas);
        }
        if let Some(req) = raw_json
            .get_mut("extensionsRequired")
            .and_then(Value::as_array_mut)
        {
            req.retain(|v| v.as_str() != Some("EXT_meshopt_compression"));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// glTF 2.0 / GLB Loader (multi-mesh, full node transform hierarchy, PBR maps)
// ---------------------------------------------------------------------------

fn load_gltf_or_glb(path: &Path, options: &ImportOptions) -> Result<ImportedScene, String> {
    let raw = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    validate_gltf_asset(path, &raw)?;
    let mut gltf = gltf::Gltf::from_slice(&raw).map_err(|e| format!("parse glTF {}: {e}", path.display()))?;
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));

    // Load all buffers (GLB binary chunk, data URI, or external .bin file).
    let mut buffers: Vec<Vec<u8>> = Vec::with_capacity(gltf.buffers().len());
    for buffer in gltf.buffers() {
        match buffer.source() {
            gltf::buffer::Source::Bin => {
                let blob = gltf
                    .blob
                    .as_ref()
                    .ok_or_else(|| "GLB references missing BIN chunk".to_string())?;
                buffers.push(blob.clone());
            }
            gltf::buffer::Source::Uri(uri) => {
                if let Some(bytes) = decode_data_uri(uri)? {
                    buffers.push(bytes);
                } else {
                    let buf_path = resolve_uri_path(base_dir, uri)?;
                    check_drm_path(&buf_path)?;
                    buffers.push(
                        fs::read(&buf_path)
                            .map_err(|e| format!("read glTF buffer {}: {e}", buf_path.display()))?,
                    );
                }
            }
        }
    }

    if let Some(mut patched_json) = parse_gltf_raw_json(&raw) {
        let has_meshopt = patched_json
            .get("bufferViews")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter().any(|bv| {
                    bv.get("extensions")
                        .and_then(|e| e.get("EXT_meshopt_compression"))
                        .is_some()
                })
            });
        if has_meshopt {
            decode_ext_meshopt_compression(&mut patched_json, &mut buffers)?;
            validate_gltf_raw_json_bounds(path, &patched_json)?;
            if let Ok(patched_bytes) = serde_json::to_vec(&patched_json) {
                gltf = gltf::Gltf::from_slice(&patched_bytes)
                    .map_err(|e| format!("parse decoded EXT_meshopt_compression glTF: {e}"))?;
            }
        }
    }

    // Collect every unique glTF image source into one batch decoder list.
    let mut pending_images: Vec<PendingImage> = Vec::with_capacity(gltf.images().len());
    for img in gltf.images() {
        match img.source() {
            gltf::image::Source::View { view, mime_type } => {
                let buf = buffers
                    .get(view.buffer().index())
                    .ok_or_else(|| "glTF image buffer out of bounds".to_string())?;
                let end = view
                    .offset()
                    .checked_add(view.length())
                    .ok_or_else(|| "glTF image view overflow".to_string())?;
                let bytes = buf
                    .get(view.offset()..end)
                    .ok_or_else(|| "glTF image view out of bounds".to_string())?
                    .to_vec();
                pending_images.push(PendingImage::Bytes {
                    bytes,
                    mime_hint: mime_type.to_string(),
                });
            }
            gltf::image::Source::Uri { uri, mime_type } => {
                if let Some(bytes) = decode_data_uri(uri)? {
                    pending_images.push(PendingImage::Bytes {
                        bytes,
                        mime_hint: mime_type.unwrap_or("").to_string(),
                    });
                } else {
                    let img_path = resolve_uri_path(base_dir, uri)?;
                    check_drm_path(&img_path)?;
                    pending_images.push(PendingImage::File(img_path));
                }
            }
        }
    }
    let mut images = decode_images_batch(&pending_images, options.max_texture_dim)?;

    // Gather all (gltf_node_index, node_transform, mesh_index) instances across the default scene (or all meshes).
    let mut mesh_instances: Vec<(Option<usize>, Mat4, gltf::Mesh<'_>)> = Vec::new();
    if let Some(scene) = gltf.default_scene().or_else(|| gltf.scenes().next()) {
        for root in scene.nodes() {
            collect_gltf_nodes(&root, Mat4::IDENTITY, &mut mesh_instances);
        }
    } else {
        for mesh in gltf.meshes() {
            mesh_instances.push((None, Mat4::IDENTITY, mesh));
        }
    }

    let mut solid_cache: HashMap<[u8; 4], usize> = HashMap::new();
    let mut intern_solid = |images: &mut Vec<DecodedImage>, rgba: [u8; 4]| -> usize {
        if let Some(&id) = solid_cache.get(&rgba) {
            return id;
        }
        let id = images.len();
        images.push(DecodedImage {
            width: 2,
            height: 2,
            rgba: rgba.repeat(4),
        });
        solid_cache.insert(rgba, id);
        id
    };

    let raw_json_for_names = parse_gltf_raw_json(&raw);
    let mut parts: Vec<ImportedPart> = Vec::new();
    for (node_idx, (gltf_node_idx, world, mesh)) in mesh_instances.into_iter().enumerate() {
        let normal_mat = Mat3::from_mat4(world).inverse().transpose();
        for (prim_idx, primitive) in mesh.primitives().enumerate() {
            if parts.len() >= MAX_INSTANCES as usize {
                return Err(format!(
                    "imported glTF exceeds MAX_INSTANCES ({MAX_INSTANCES}) primitives"
                ));
            }
            let reader = primitive.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
            let Some(pos_iter) = reader.read_positions() else {
                continue;
            };
            let raw_positions: Vec<[f32; 3]> = pos_iter.collect();
            if raw_positions.is_empty() {
                continue;
            }
            let raw_indices: Vec<u32> = match reader.read_indices() {
                Some(idx) => idx.into_u32().collect(),
                None => (0..raw_positions.len() as u32).collect(),
            };
            let mut indices = triangulate_mode(primitive.mode(), &raw_indices)?;
            if indices.is_empty() {
                continue;
            }
            if world.determinant() < 0.0 {
                for tri in indices.as_chunks_mut::<3>().0 {
                    tri.swap(1, 2);
                }
            }

            let positions: Vec<[f32; 3]> = raw_positions
                .iter()
                .map(|p| world.transform_point3(Vec3::from_array(*p)).to_array())
                .collect();

            let normals: Vec<[f32; 3]> = match reader.read_normals() {
                Some(n_iter) => n_iter
                    .map(|n| {
                        let v = normal_mat * Vec3::from_array(n);
                        v.try_normalize().unwrap_or(Vec3::Y).to_array()
                    })
                    .collect(),
                None => compute_smooth_normals(&positions, &indices),
            };

            let texcoords: Vec<[f32; 2]> = match reader.read_tex_coords(0) {
                Some(tc) => tc.into_f32().collect(),
                None => vec![[0.0, 0.0]; positions.len()],
            };

            let material = primitive.material();
            let pbr = material.pbr_metallic_roughness();
            let base_tex = pbr.base_color_texture().map(|t| t.texture().source().index());
            let mr_tex = pbr
                .metallic_roughness_texture()
                .map(|t| t.texture().source().index());
            let emissive_tex = material.emissive_texture().map(|t| t.texture().source().index());
            let normal_tex = material.normal_texture().map(|t| (t.texture().source().index(), t.scale()));
            let occlusion_tex = material.occlusion_texture().map(|t| t.texture().source().index());

            let base_color = Some(base_tex.unwrap_or_else(|| {
                let f = pbr.base_color_factor();
                intern_solid(&mut images, linear_rgba_to_srgb_bytes(f))
            }));
            let metallic_roughness = Some(mr_tex.unwrap_or_else(|| {
                let rough = (pbr.roughness_factor().clamp(0.0, 1.0) * 255.0).round() as u8;
                let metal = (pbr.metallic_factor().clamp(0.0, 1.0) * 255.0).round() as u8;
                intern_solid(&mut images, [255, rough, metal, 255])
            }));

            let tangents = if normal_tex.is_some() {
                match reader.read_tangents() {
                    Some(t_iter) => sanitize_tangents(
                        &normals,
                        &t_iter
                            .map(|t| {
                                let transformed = (Mat3::from_mat4(world) * Vec3::new(t[0], t[1], t[2]))
                                    .try_normalize()
                                    .unwrap_or(Vec3::X);
                                [transformed.x, transformed.y, transformed.z, if t[3] < 0.0 { -1.0 } else { 1.0 }]
                            })
                            .collect::<Vec<_>>(),
                    ),
                    None => compute_tangents(&positions, &normals, &texcoords, &indices),
                }
            } else {
                Vec::new()
            };

            let skin_joints: Vec<[u16; 4]> = match reader.read_joints(0) {
                Some(j_iter) => j_iter.into_u16().collect(),
                None => Vec::new(),
            };
            let skin_weights: Vec<[f32; 4]> = match reader.read_weights(0) {
                Some(w_iter) => w_iter.into_f32().collect(),
                None => Vec::new(),
            };
            let bind_vertices: Vec<Vertex> = if !skin_joints.is_empty() {
                let raw_normals: Vec<[f32; 3]> = match reader.read_normals() {
                    Some(n_iter) => n_iter.collect(),
                    None => compute_smooth_normals(&raw_positions, &indices),
                };
                raw_positions
                    .iter()
                    .copied()
                    .zip(raw_normals)
                    .map(|(position, normal)| Vertex { position, normal })
                    .collect()
            } else {
                Vec::new()
            };

            let vertices: Vec<Vertex> = positions
                .into_iter()
                .zip(normals)
                .map(|(position, normal)| Vertex { position, normal })
                .collect();

            let node_name = gltf_node_idx.and_then(|ni| {
                raw_json_for_names
                    .as_ref()
                    .and_then(|j| j.get("nodes"))
                    .and_then(|n| n.get(ni))
                    .and_then(|n| n.get("name"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            });
            let mesh_name = raw_json_for_names
                .as_ref()
                .and_then(|j| j.get("meshes"))
                .and_then(|m| m.get(mesh.index()))
                .and_then(|m| m.get("name"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let mesh_label = mesh_name.as_deref().unwrap_or("");
            let mat_label = material
                .index()
                .and_then(|mi| {
                    raw_json_for_names
                        .as_ref()
                        .and_then(|j| j.get("materials"))
                        .and_then(|m| m.get(mi))
                        .and_then(|m| m.get("name"))
                        .and_then(Value::as_str)
                })
                .unwrap_or("");
            let name = match (mesh_label.is_empty(), mat_label.is_empty()) {
                (false, false) => format!("node{node_idx}_{mesh_label}_{mat_label}_p{prim_idx}"),
                (false, true) => format!("node{node_idx}_{mesh_label}_p{prim_idx}"),
                (true, false) => format!("node{node_idx}_mesh{}_{mat_label}_p{prim_idx}", mesh.index()),
                (true, true) => format!("node{node_idx}_mesh{}_p{prim_idx}", mesh.index()),
            };

            let alpha_cutoff = match material.alpha_mode() {
                gltf::material::AlphaMode::Mask => material.alpha_cutoff().unwrap_or(0.5),
                _ => 0.0,
            };
            let alpha_blend = matches!(material.alpha_mode(), gltf::material::AlphaMode::Blend);
            let double_sided = material.double_sided();
            let pbr_mr = material.pbr_metallic_roughness();
            let bcf = pbr_mr.base_color_factor();
            let base_color_factor = [bcf[0], bcf[1], bcf[2]];
            let metallic_factor = pbr_mr.metallic_factor();
            let roughness_factor = pbr_mr.roughness_factor();

            parts.push(ImportedPart {
                name,
                mesh: IndexedMesh {
                    vertices,
                    indices,
                    emission: material.emissive_factor(),
                },
                texcoords,
                tangents,
                base_color,
                metallic_roughness,
                emissive: emissive_tex,
                normal: normal_tex.map(|(id, _)| id),
                occlusion: occlusion_tex,
                normal_scale: normal_tex.map_or(1.0, |(_, scale)| scale),
                alpha_cutoff,
                double_sided,
                alpha_blend,
                base_color_factor,
                metallic_factor,
                roughness_factor,
                skin_joints,
                skin_weights,
                bind_vertices,
                node_name,
                mesh_name,
            });
        }
    }

    if parts.is_empty() {
        return Err(format!("no triangle meshes found in {}", path.display()));
    }

    let conversions_applied = apply_channel_conventions(&mut images, &parts, options);
    let mut part_refs: Vec<&mut ImportedPart> = parts.iter_mut().collect();
    normalize_or_scale_parts(&mut part_refs, options);
    let (bounds_min, bounds_max, total_vertices, total_triangles) = compute_scene_stats(&parts);
    let (skeleton_joints, animations, morph_target_count, morph_target_names, morph_target_sets) =
        extract_gltf_skeleton_and_morphs(&gltf, &raw, &buffers);

    Ok(ImportedScene {
        source_path: path.display().to_string(),
        format: if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("glb"))
        {
            "glb".into()
        } else {
            "gltf".into()
        },
        convention: options.convention,
        images,
        parts,
        bounds_min,
        bounds_max,
        total_vertices,
        total_triangles,
        conversions_applied,
        skeleton_joints,
        animations,
        morph_target_count,
        morph_target_names,
        morph_target_sets,
    })
}

enum DecodedVec3Accessor {
    Sparse(Vec<(u32, [f32; 3])>),
    Dense(Vec<[f32; 3]>),
}

fn gltf_buffer_view_slice<'a>(
    view: &gltf::buffer::View<'_>,
    buffers: &'a [Vec<u8>],
) -> Option<&'a [u8]> {
    let buf = buffers.get(view.buffer().index())?;
    let end = view.offset().checked_add(view.length())?;
    buf.get(view.offset()..end)
}

fn decode_gltf_component_f32(
    bytes: &[u8],
    data_type: gltf::accessor::DataType,
    normalized: bool,
) -> Option<f32> {
    use gltf::accessor::DataType;
    match data_type {
        DataType::F32 => {
            let arr: [u8; 4] = bytes.get(0..4)?.try_into().ok()?;
            let v = f32::from_le_bytes(arr);
            Some(if v.is_finite() { v } else { 0.0 })
        }
        DataType::I8 => {
            let v = *bytes.first()? as i8 as f32;
            Some(if normalized { (v / 127.0).max(-1.0) } else { v })
        }
        DataType::U8 => {
            let v = *bytes.first()? as f32;
            Some(if normalized { v / 255.0 } else { v })
        }
        DataType::I16 => {
            let arr: [u8; 2] = bytes.get(0..2)?.try_into().ok()?;
            let v = i16::from_le_bytes(arr) as f32;
            Some(if normalized { (v / 32767.0).max(-1.0) } else { v })
        }
        DataType::U16 => {
            let arr: [u8; 2] = bytes.get(0..2)?.try_into().ok()?;
            let v = u16::from_le_bytes(arr) as f32;
            Some(if normalized { v / 65535.0 } else { v })
        }
        DataType::U32 => {
            let arr: [u8; 4] = bytes.get(0..4)?.try_into().ok()?;
            Some(u32::from_le_bytes(arr) as f32)
        }
    }
}

fn decode_gltf_vec3(
    bytes: &[u8],
    data_type: gltf::accessor::DataType,
    normalized: bool,
) -> Option<[f32; 3]> {
    let comp_size = data_type.size();
    let x = decode_gltf_component_f32(bytes.get(0..comp_size)?, data_type, normalized)?;
    let y = decode_gltf_component_f32(bytes.get(comp_size..2 * comp_size)?, data_type, normalized)?;
    let z = decode_gltf_component_f32(
        bytes.get(2 * comp_size..3 * comp_size)?,
        data_type,
        normalized,
    )?;
    Some([x, y, z])
}

fn read_gltf_sparse_vec3_pairs(
    sparse: &gltf::accessor::sparse::Sparse<'_>,
    accessor: &gltf::Accessor<'_>,
    buffers: &[Vec<u8>],
) -> Option<Vec<(u32, [f32; 3])>> {
    let sparse_count = sparse.count();
    if sparse_count == 0 {
        return Some(Vec::new());
    }
    let data_type = accessor.data_type();
    let normalized = accessor.normalized();
    let elem_size = 3usize.checked_mul(data_type.size())?;

    let indices = sparse.indices();
    let idx_view = indices.view();
    let idx_slice = gltf_buffer_view_slice(&idx_view, buffers)?;
    let idx_type = indices.index_type();
    let idx_size = idx_type.size();
    let idx_stride = idx_view.stride().unwrap_or(idx_size).max(idx_size);
    let idx_base = indices.offset();

    let values = sparse.values();
    let val_view = values.view();
    let val_slice = gltf_buffer_view_slice(&val_view, buffers)?;
    let val_stride = val_view.stride().unwrap_or(elem_size).max(elem_size);
    let val_base = values.offset();

    let max_count = accessor.count() as u32;
    let mut pairs = Vec::with_capacity(sparse_count);
    for i in 0..sparse_count {
        let i_off = idx_base.checked_add(i.checked_mul(idx_stride)?)?;
        let idx_bytes = idx_slice.get(i_off..i_off.checked_add(idx_size)?)?;
        let vi = match idx_type {
            gltf::accessor::sparse::IndexType::U8 => u32::from(idx_bytes[0]),
            gltf::accessor::sparse::IndexType::U16 => {
                u32::from(u16::from_le_bytes([idx_bytes[0], idx_bytes[1]]))
            }
            gltf::accessor::sparse::IndexType::U32 => {
                u32::from_le_bytes([idx_bytes[0], idx_bytes[1], idx_bytes[2], idx_bytes[3]])
            }
        };
        let v_off = val_base.checked_add(i.checked_mul(val_stride)?)?;
        let val_bytes = val_slice.get(v_off..v_off.checked_add(elem_size)?)?;
        let vec = decode_gltf_vec3(val_bytes, data_type, normalized)?;
        if vi < max_count {
            pairs.push((vi, vec));
        }
    }
    Some(pairs)
}

/// Safely decode a glTF `VEC3` morph delta accessor (supports dense, sparse-only, and sparse-over-dense).
fn read_gltf_vec3_accessor(
    accessor: &gltf::Accessor<'_>,
    buffers: &[Vec<u8>],
) -> Option<DecodedVec3Accessor> {
    if accessor.dimensions() != gltf::accessor::Dimensions::Vec3 {
        return None;
    }
    let data_type = accessor.data_type();
    let normalized = accessor.normalized();
    let elem_size = 3usize.checked_mul(data_type.size())?;
    let count = accessor.count();

    if let Some(view) = accessor.view() {
        let slice = gltf_buffer_view_slice(&view, buffers)?;
        let stride = view.stride().unwrap_or(elem_size).max(elem_size);
        let base = accessor.offset();
        let mut dense = Vec::with_capacity(count);
        for i in 0..count {
            let off = base.checked_add(i.checked_mul(stride)?)?;
            let elem_bytes = slice.get(off..off.checked_add(elem_size)?)?;
            dense.push(decode_gltf_vec3(elem_bytes, data_type, normalized)?);
        }
        if let Some(sparse) = accessor.sparse() {
            for (vi, val) in read_gltf_sparse_vec3_pairs(&sparse, accessor, buffers)? {
                if let Some(slot) = dense.get_mut(vi as usize) {
                    *slot = val;
                }
            }
        }
        Some(DecodedVec3Accessor::Dense(dense))
    } else if let Some(sparse) = accessor.sparse() {
        Some(DecodedVec3Accessor::Sparse(read_gltf_sparse_vec3_pairs(
            &sparse, accessor, buffers,
        )?))
    } else {
        // Per glTF 2.0 spec, an accessor with neither `bufferView` nor `sparse` is initialized to zeros.
        Some(DecodedVec3Accessor::Sparse(Vec::new()))
    }
}

fn expand_decoded_vec3(decoded: Option<DecodedVec3Accessor>, vertex_count: usize) -> Vec<[f32; 3]> {
    match decoded {
        None => Vec::new(),
        Some(DecodedVec3Accessor::Dense(mut v)) => {
            v.resize(vertex_count, [0.0; 3]);
            v
        }
        Some(DecodedVec3Accessor::Sparse(pairs)) => {
            let mut out = vec![[0.0; 3]; vertex_count];
            for (vi, val) in pairs {
                if let Some(slot) = out.get_mut(vi as usize) {
                    *slot = val;
                }
            }
            out
        }
    }
}

fn extract_gltf_target_names_json(
    raw_json: Option<&Value>,
    mesh_index: usize,
    primitive_index: Option<usize>,
) -> Vec<String> {
    let from_mesh = raw_json
        .and_then(|j| j.get("meshes"))
        .and_then(|m| m.get(mesh_index))
        .and_then(|m| m.get("extras"))
        .and_then(|e| e.get("targetNames"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if !from_mesh.is_empty() {
        return from_mesh;
    }
    let Some(prim_idx) = primitive_index else {
        return Vec::new();
    };
    raw_json
        .and_then(|j| j.get("meshes"))
        .and_then(|m| m.get(mesh_index))
        .and_then(|m| m.get("primitives"))
        .and_then(|p| p.get(prim_idx))
        .and_then(|p| p.get("extras"))
        .and_then(|e| e.get("targetNames"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

fn accessor_is_readable(accessor: &gltf::Accessor<'_>) -> bool {
    accessor.count() > 0 && accessor.sparse().is_none_or(|s| s.count() > 0)
}

fn parse_gltf_raw_json(raw: &[u8]) -> Option<Value> {
    if raw.len() >= 20 && &raw[0..4] == b"glTF" {
        let chunk_len = u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]) as usize;
        if &raw[16..20] == b"JSON" && 20usize.checked_add(chunk_len).is_some_and(|end| end <= raw.len()) {
            return serde_json::from_slice(&raw[20..20 + chunk_len]).ok();
        }
        return None;
    }
    serde_json::from_slice(raw).ok()
}

#[allow(clippy::type_complexity)]
fn extract_gltf_skeleton_and_morphs(
    gltf: &gltf::Gltf,
    raw: &[u8],
    buffers: &[Vec<u8>],
) -> (
    Vec<ImportedJoint>,
    Vec<AnimationClip>,
    usize,
    Vec<String>,
    Vec<ImportedMorphTargets>,
) {
    let raw_json = parse_gltf_raw_json(raw);

    // Build parent lookup across all glTF nodes (`child_node_index -> parent_node_index`)
    // and first node reference / node-level morph weight override per mesh.
    let mut node_parent: HashMap<usize, usize> = HashMap::new();
    let mut mesh_node_info: HashMap<usize, (usize, Option<Vec<f32>>)> = HashMap::new();
    for node in gltf.nodes() {
        for child in node.children() {
            node_parent.insert(child.index(), node.index());
        }
        if let Some(mesh) = node.mesh() {
            let weights_override = node.weights().map(|w| w.to_vec());
            mesh_node_info
                .entry(mesh.index())
                .and_modify(|entry| {
                    if entry.1.is_none() && weights_override.is_some() {
                        entry.1 = weights_override.clone();
                    }
                })
                .or_insert((node.index(), weights_override));
        }
    }

    let mut skeleton_joints: Vec<ImportedJoint> = Vec::new();
    let mut global_node_to_joint: HashMap<usize, usize> = HashMap::new();
    for skin in gltf.skins() {
        let joints: Vec<gltf::Node<'_>> = skin.joints().collect();
        let base_index = skeleton_joints.len();
        let mut node_to_joint: HashMap<usize, usize> = HashMap::with_capacity(joints.len());
        for (local_idx, joint_node) in joints.iter().enumerate() {
            node_to_joint.insert(joint_node.index(), base_index + local_idx);
            global_node_to_joint.insert(joint_node.index(), base_index + local_idx);
        }

        let ibms: Vec<[[f32; 4]; 4]> = skin
            .reader(|b| buffers.get(b.index()).map(Vec::as_slice))
            .read_inverse_bind_matrices()
            .map(|iter| iter.collect())
            .unwrap_or_default();

        for (local_idx, joint_node) in joints.iter().enumerate() {
            let name = raw_json
                .as_ref()
                .and_then(|j| j.get("nodes"))
                .and_then(|n| n.get(joint_node.index()))
                .and_then(|n| n.get("name"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("joint_{}", joint_node.index()));
            let parent = node_parent
                .get(&joint_node.index())
                .and_then(|parent_node_idx| node_to_joint.get(parent_node_idx).copied());
            let (translation, rotation, scale) = joint_node.transform().decomposed();
            let inverse_bind_matrix = ibms
                .get(local_idx)
                .copied()
                .unwrap_or_else(|| Mat4::IDENTITY.to_cols_array_2d());

            skeleton_joints.push(ImportedJoint {
                name,
                parent,
                translation,
                rotation,
                scale,
                inverse_bind_matrix,
            });
        }
    }

    let mut morph_target_count: usize = 0;
    let mut morph_target_names: Vec<String> = Vec::new();
    let mut morph_target_sets: Vec<ImportedMorphTargets> = Vec::new();
    for mesh in gltf.meshes() {
        let mesh_idx = mesh.index();
        let mesh_morphs = mesh
            .primitives()
            .map(|p| p.morph_targets().count())
            .max()
            .unwrap_or(0);
        morph_target_count += mesh_morphs;

        let mesh_extras_names = extract_gltf_target_names_json(raw_json.as_ref(), mesh_idx, None);
        morph_target_names.extend(mesh_extras_names.iter().cloned());

        if mesh_morphs == 0 {
            continue;
        }

        let mesh_name = raw_json
            .as_ref()
            .and_then(|j| j.get("meshes"))
            .and_then(|m| m.get(mesh_idx))
            .and_then(|m| m.get("name"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let (node_index, node_weights) = mesh_node_info
            .get(&mesh_idx)
            .map(|(ni, w)| (Some(*ni), w.as_deref()))
            .unwrap_or((None, None));
        let default_weights = node_weights.or_else(|| mesh.weights()).unwrap_or(&[]);

        for (prim_idx, primitive) in mesh.primitives().enumerate() {
            let prim_targets: Vec<gltf::mesh::MorphTarget<'_>> =
                primitive.morph_targets().collect();
            if prim_targets.is_empty() {
                continue;
            }
            let vertex_count = primitive
                .get(&gltf::mesh::Semantic::Positions)
                .map(|a| a.count())
                .or_else(|| {
                    prim_targets.first().and_then(|mt| {
                        mt.positions()
                            .or_else(|| mt.normals())
                            .or_else(|| mt.tangents())
                            .map(|a| a.count())
                    })
                })
                .unwrap_or(0);
            let prim_names =
                extract_gltf_target_names_json(raw_json.as_ref(), mesh_idx, Some(prim_idx));

            let mut target_set = MorphTargetSet::new(vertex_count);
            for (t_idx, mt) in prim_targets.iter().enumerate() {
                let target_name = prim_names
                    .get(t_idx)
                    .cloned()
                    .unwrap_or_else(|| format!("target_{t_idx}"));
                let default_weight = default_weights.get(t_idx).copied().unwrap_or(0.0);

                let pos = mt
                    .positions()
                    .and_then(|acc| read_gltf_vec3_accessor(&acc, buffers));
                let nrm = mt
                    .normals()
                    .and_then(|acc| read_gltf_vec3_accessor(&acc, buffers));
                let tan = mt
                    .tangents()
                    .and_then(|acc| read_gltf_vec3_accessor(&acc, buffers));

                let any_dense = matches!(pos, Some(DecodedVec3Accessor::Dense(_)))
                    || matches!(nrm, Some(DecodedVec3Accessor::Dense(_)))
                    || matches!(tan, Some(DecodedVec3Accessor::Dense(_)));

                let target = if any_dense {
                    let positions = expand_decoded_vec3(pos, vertex_count);
                    let normals = expand_decoded_vec3(nrm, vertex_count);
                    let tangents = expand_decoded_vec3(tan, vertex_count);
                    NamedMorphTarget::dense(
                        target_name,
                        default_weight,
                        positions,
                        normals,
                        tangents,
                    )
                } else {
                    type DeltaTriple = ([f32; 3], [f32; 3], [f32; 3]);
                    let mut by_vert: BTreeMap<u32, DeltaTriple> = BTreeMap::new();
                    if let Some(DecodedVec3Accessor::Sparse(pairs)) = pos {
                        for (vi, v) in pairs {
                            by_vert
                                .entry(vi)
                                .or_insert(([0.0; 3], [0.0; 3], [0.0; 3]))
                                .0 = v;
                        }
                    }
                    if let Some(DecodedVec3Accessor::Sparse(pairs)) = nrm {
                        for (vi, v) in pairs {
                            by_vert
                                .entry(vi)
                                .or_insert(([0.0; 3], [0.0; 3], [0.0; 3]))
                                .1 = v;
                        }
                    }
                    if let Some(DecodedVec3Accessor::Sparse(pairs)) = tan {
                        for (vi, v) in pairs {
                            by_vert
                                .entry(vi)
                                .or_insert(([0.0; 3], [0.0; 3], [0.0; 3]))
                                .2 = v;
                        }
                    }
                    let deltas = by_vert
                        .into_iter()
                        .map(|(vi, (p, n, t))| SparseMorphDelta::new(vi, p, n, t))
                        .collect();
                    NamedMorphTarget::sparse(target_name, default_weight, deltas)
                };
                target_set.push(target);
            }

            morph_target_sets.push(ImportedMorphTargets {
                mesh_index: mesh_idx,
                primitive_index: prim_idx,
                node_index,
                mesh_name: mesh_name.clone(),
                target_set,
            });
        }
    }

    // Extract skeletal AnimationClips mapped to joint indices and morph weight tracks.
    let mut animations: Vec<AnimationClip> = Vec::new();
    for anim in gltf.animations() {
        let mut channels = Vec::new();
        let mut morph_tracks = Vec::new();
        let mut duration = 0.0f32;
        for ch in anim.channels() {
            let target_node_obj = ch.target().node();
            let target_node = target_node_obj.index();
            let prop = ch.target().property();
            let interp = match ch.sampler().interpolation() {
                gltf::animation::Interpolation::Step => Interpolation::Step,
                gltf::animation::Interpolation::Linear => Interpolation::Linear,
                gltf::animation::Interpolation::CubicSpline => Interpolation::CubicSpline,
            };

            if !accessor_is_readable(&ch.sampler().input())
                || !accessor_is_readable(&ch.sampler().output())
            {
                continue;
            }

            if prop == gltf::animation::Property::MorphTargetWeights {
                let reader = ch.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
                let Some(inputs) = reader.read_inputs() else {
                    continue;
                };
                let times: Vec<f32> = inputs.collect();
                if times.is_empty() {
                    continue;
                }
                if let Some(&last_t) = times.last() {
                    duration = duration.max(last_t);
                }
                let Some(gltf::animation::util::ReadOutputs::MorphTargetWeights(w_iter)) =
                    reader.read_outputs()
                else {
                    continue;
                };
                let values: Vec<f32> = w_iter.into_f32().collect();

                let mut target_count = target_node_obj
                    .mesh()
                    .map(|m| {
                        m.primitives()
                            .map(|p| p.morph_targets().count())
                            .max()
                            .unwrap_or(0)
                            .max(m.weights().map_or(0, |w| w.len()))
                    })
                    .unwrap_or(0);
                if target_count == 0 {
                    let divisor = match interp {
                        Interpolation::CubicSpline => times.len().saturating_mul(3),
                        Interpolation::Step | Interpolation::Linear => times.len(),
                    };
                    if divisor > 0 && values.len().is_multiple_of(divisor) {
                        target_count = values.len() / divisor;
                    }
                }
                if target_count == 0 {
                    continue;
                }

                let mut target_names = target_node_obj
                    .mesh()
                    .map(|m| extract_gltf_target_names_json(raw_json.as_ref(), m.index(), Some(0)))
                    .unwrap_or_default();
                if !target_names.is_empty() && target_names.len() < target_count {
                    for i in target_names.len()..target_count {
                        target_names.push(format!("target_{i}"));
                    }
                }
                let target_name = raw_json
                    .as_ref()
                    .and_then(|j| j.get("nodes"))
                    .and_then(|n| n.get(target_node))
                    .and_then(|n| n.get("name"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        target_node_obj.mesh().and_then(|m| {
                            raw_json
                                .as_ref()
                                .and_then(|j| j.get("meshes"))
                                .and_then(|ms| ms.get(m.index()))
                                .and_then(|ms| ms.get("name"))
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .map(str::to_string)
                        })
                    })
                    .unwrap_or_else(|| format!("node_{target_node}"));

                morph_tracks.push(MorphWeightTrack {
                    target_name,
                    target_node_index: Some(target_node),
                    target_names,
                    target_count,
                    interpolation: interp,
                    times,
                    values,
                });
                continue;
            }

            let Some(&joint_index) = global_node_to_joint.get(&target_node) else {
                continue;
            };
            let reader = ch.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
            let Some(inputs) = reader.read_inputs() else {
                continue;
            };
            let times: Vec<f32> = inputs.collect();
            if let Some(&last_t) = times.last() {
                duration = duration.max(last_t);
            }
            let Some(outputs) = reader.read_outputs() else {
                continue;
            };
            let values = match outputs {
                gltf::animation::util::ReadOutputs::Translations(it) => {
                    ChannelValues::Translation(it.map(Vec3::from_array).collect())
                }
                gltf::animation::util::ReadOutputs::Rotations(it) => ChannelValues::Rotation(
                    it.into_f32()
                        .map(|q| Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize())
                        .collect(),
                ),
                gltf::animation::util::ReadOutputs::Scales(it) => {
                    ChannelValues::Scale(it.map(Vec3::from_array).collect())
                }
                gltf::animation::util::ReadOutputs::MorphTargetWeights(_) => continue,
            };
            channels.push(AnimChannel {
                joint_index,
                interpolation: interp,
                times,
                values,
            });
        }
        if !channels.is_empty() || !morph_tracks.is_empty() {
            let anim_name = raw_json
                .as_ref()
                .and_then(|j| j.get("animations"))
                .and_then(|a| a.get(anim.index()))
                .and_then(|a| a.get("name"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("anim_{}", anim.index()));
            animations.push(AnimationClip {
                name: anim_name,
                duration,
                channels,
                morph_tracks,
            });
        }
    }

    (
        skeleton_joints,
        animations,
        morph_target_count,
        morph_target_names,
        morph_target_sets,
    )
}

fn collect_gltf_nodes<'a>(
    node: &gltf::Node<'a>,
    parent: Mat4,
    out: &mut Vec<(Option<usize>, Mat4, gltf::Mesh<'a>)>,
) {
    let local = Mat4::from_cols_array_2d(&node.transform().matrix());
    let world = parent * local;
    if let Some(mesh) = node.mesh() {
        out.push((Some(node.index()), world, mesh));
    }
    for child in node.children() {
        collect_gltf_nodes(&child, world, out);
    }
}

fn triangulate_mode(mode: gltf::mesh::Mode, indices: &[u32]) -> Result<Vec<u32>, String> {
    match mode {
        gltf::mesh::Mode::Triangles => {
            let valid = (indices.len() / 3) * 3;
            Ok(indices[..valid].to_vec())
        }
        gltf::mesh::Mode::TriangleStrip => {
            let mut out = Vec::new();
            for i in 0..indices.len().saturating_sub(2) {
                let (a, b, c) = (indices[i], indices[i + 1], indices[i + 2]);
                if i % 2 == 0 {
                    out.extend_from_slice(&[a, b, c]);
                } else {
                    out.extend_from_slice(&[b, a, c]);
                }
            }
            Ok(out)
        }
        gltf::mesh::Mode::TriangleFan => {
            let mut out = Vec::new();
            for i in 1..indices.len().saturating_sub(1) {
                out.extend_from_slice(&[indices[0], indices[i], indices[i + 1]]);
            }
            Ok(out)
        }
        _ => Ok(Vec::new()),
    }
}

// ---------------------------------------------------------------------------
// Wavefront OBJ + MTL Loader
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct MtlMaterial {
    kd: [f32; 3],
    ke: [f32; 3],
    roughness: f32,
    metallic: f32,
    map_kd: Option<PathBuf>,
    map_mr: Option<PathBuf>,
    map_emissive: Option<PathBuf>,
    map_normal: Option<PathBuf>,
}

fn load_obj_with_mtl(path: &Path, options: &ImportOptions) -> Result<ImportedScene, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read OBJ {}: {e}", path.display()))?;
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));

    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut normals_raw: Vec<[f32; 3]> = Vec::new();
    let mut materials: BTreeMap<String, MtlMaterial> = BTreeMap::new();
    let mut current_mat = String::from("default");
    type ObjTriGroup = Vec<[(i32, i32, i32); 3]>;
    let mut groups: BTreeMap<String, ObjTriGroup> = BTreeMap::new();

    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut tokens = line.split_whitespace();
        let Some(cmd) = tokens.next() else { continue };
        match cmd {
            "mtllib" => {
                let rel = tokens.collect::<Vec<_>>().join(" ");
                let mtl_path = resolve_uri_path(base_dir, &rel)?;
                if mtl_path.exists() {
                    check_drm_path(&mtl_path)?;
                    parse_mtl_into(&mtl_path, &mut materials)?;
                }
            }
            "usemtl" => {
                current_mat = tokens.next().unwrap_or("default").to_string();
            }
            "v" => {
                let coords: Vec<f32> = tokens.filter_map(|t| t.parse().ok()).collect();
                if coords.len() >= 3 {
                    positions.push([coords[0], coords[1], coords[2]]);
                }
            }
            "vt" => {
                let coords: Vec<f32> = tokens.filter_map(|t| t.parse().ok()).collect();
                if coords.len() >= 2 {
                    uvs.push([coords[0], 1.0 - coords[1]]);
                }
            }
            "vn" => {
                let coords: Vec<f32> = tokens.filter_map(|t| t.parse().ok()).collect();
                if coords.len() >= 3 {
                    normals_raw.push([coords[0], coords[1], coords[2]]);
                }
            }
            "f" => {
                let face: Vec<(i32, i32, i32)> = tokens.map(parse_obj_vertex_tuple).collect();
                if face.len() >= 3 {
                    let tris = groups.entry(current_mat.clone()).or_default();
                    for i in 1..(face.len() - 1) {
                        tris.push([face[0], face[i], face[i + 1]]);
                    }
                }
            }
            _ => {}
        }
    }

    if groups.is_empty() || positions.is_empty() {
        return Err(format!("OBJ {} contains no faces or vertices", path.display()));
    }

    // Collect image paths from referenced materials.
    let mut path_to_id: HashMap<PathBuf, usize> = HashMap::new();
    let mut pending: Vec<PendingImage> = Vec::new();
    let mut intern_tex = |p: &Option<PathBuf>| -> Option<usize> {
        let p = p.as_ref()?;
        if !p.exists() {
            return None;
        }
        if let Some(&id) = path_to_id.get(p) {
            return Some(id);
        }
        let id = pending.len();
        path_to_id.insert(p.clone(), id);
        pending.push(PendingImage::File(p.clone()));
        Some(id)
    };

    let mut mat_slots: HashMap<String, (MtlMaterial, [Option<usize>; 4])> = HashMap::new();
    for mat_name in groups.keys() {
        let mtl = materials.get(mat_name).cloned().unwrap_or(MtlMaterial {
            kd: [0.8, 0.8, 0.8],
            ke: [0.0, 0.0, 0.0],
            roughness: 0.65,
            metallic: 0.0,
            ..Default::default()
        });
        let slots = [
            intern_tex(&mtl.map_kd),
            intern_tex(&mtl.map_mr),
            intern_tex(&mtl.map_emissive),
            intern_tex(&mtl.map_normal),
        ];
        mat_slots.insert(mat_name.clone(), (mtl, slots));
    }

    let mut images = decode_images_batch(&pending, options.max_texture_dim)?;
    let mut parts = Vec::with_capacity(groups.len());

    for (mat_name, tris) in groups {
        let (mtl, slots) = &mat_slots[&mat_name];
        let mut dedup: HashMap<(i32, i32, i32), u32> = HashMap::new();
        let mut part_pos = Vec::new();
        let mut part_uv = Vec::new();
        let mut part_norm = Vec::new();
        let mut indices = Vec::with_capacity(tris.len() * 3);
        let mut missing_normals = false;

        for tri in tris {
            for v_key in tri {
                let idx = if let Some(&existing) = dedup.get(&v_key) {
                    existing
                } else {
                    let p_idx = resolve_obj_index(v_key.0, positions.len())
                        .ok_or_else(|| "OBJ vertex index out of bounds".to_string())?;
                    let uv = resolve_obj_index(v_key.1, uvs.len())
                        .map_or([0.0, 0.0], |i| uvs[i]);
                    let n = match resolve_obj_index(v_key.2, normals_raw.len()) {
                        Some(i) => normals_raw[i],
                        None => {
                            missing_normals = true;
                            [0.0, 1.0, 0.0]
                        }
                    };
                    let new_idx = part_pos.len() as u32;
                    dedup.insert(v_key, new_idx);
                    part_pos.push(positions[p_idx]);
                    part_uv.push(uv);
                    part_norm.push(n);
                    new_idx
                };
                indices.push(idx);
            }
        }

        if missing_normals {
            part_norm = compute_smooth_normals(&part_pos, &indices);
        }
        let base_color = Some(slots[0].unwrap_or_else(|| {
            let id = images.len();
            let srgb = linear_rgba_to_srgb_bytes([mtl.kd[0], mtl.kd[1], mtl.kd[2], 1.0]);
            images.push(DecodedImage {
                width: 2,
                height: 2,
                rgba: srgb.repeat(4),
            });
            id
        }));
        let metallic_roughness = Some(slots[1].unwrap_or_else(|| {
            let id = images.len();
            let rough = (mtl.roughness.clamp(0.0, 1.0) * 255.0).round() as u8;
            let metal = (mtl.metallic.clamp(0.0, 1.0) * 255.0).round() as u8;
            images.push(DecodedImage {
                width: 2,
                height: 2,
                rgba: [255, rough, metal, 255].repeat(4),
            });
            id
        }));
        let tangents = if slots[3].is_some() {
            compute_tangents(&part_pos, &part_norm, &part_uv, &indices)
        } else {
            Vec::new()
        };
        let vertices = part_pos
            .into_iter()
            .zip(part_norm)
            .map(|(position, normal)| Vertex { position, normal })
            .collect();
        parts.push(ImportedPart {
            name: mat_name,
            mesh: IndexedMesh {
                vertices,
                indices,
                emission: mtl.ke,
            },
            texcoords: part_uv,
            tangents,
            base_color,
            metallic_roughness,
            emissive: slots[2],
            normal: slots[3],
            occlusion: None,
            normal_scale: 1.0,
            alpha_cutoff: 0.0,
            double_sided: false,
            alpha_blend: false,
            base_color_factor: [1.0; 3],
            metallic_factor: 0.0,
            roughness_factor: 0.85,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            bind_vertices: Vec::new(),
            node_name: None,
            mesh_name: None,
        });
    }

    let conversions_applied = apply_channel_conventions(&mut images, &parts, options);
    let mut part_refs: Vec<&mut ImportedPart> = parts.iter_mut().collect();
    normalize_or_scale_parts(&mut part_refs, options);
    let (bounds_min, bounds_max, total_vertices, total_triangles) = compute_scene_stats(&parts);

    Ok(ImportedScene {
        source_path: path.display().to_string(),
        format: "obj".into(),
        convention: options.convention,
        images,
        parts,
        bounds_min,
        bounds_max,
        total_vertices,
        total_triangles,
        conversions_applied,
        skeleton_joints: Vec::new(),
        animations: Vec::new(),
        morph_target_count: 0,
        morph_target_names: Vec::new(),
        morph_target_sets: Vec::new(),
    })
}

fn parse_mtl_into(path: &Path, out: &mut BTreeMap<String, MtlMaterial>) -> Result<(), String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read MTL {}: {e}", path.display()))?;
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut active: Option<String> = None;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut tokens = line.split_whitespace();
        let Some(cmd) = tokens.next() else { continue };
        match cmd {
            "newmtl" => {
                if let Some(name) = tokens.next() {
                    active = Some(name.to_string());
                    out.entry(name.to_string()).or_insert_with(|| MtlMaterial {
                        kd: [0.8, 0.8, 0.8],
                        ke: [0.0, 0.0, 0.0],
                        roughness: 0.6,
                        metallic: 0.0,
                        ..Default::default()
                    });
                }
            }
            "Kd" => {
                if let Some(mat) = active.as_ref().and_then(|k| out.get_mut(k)) {
                    let vals: Vec<f32> = tokens.filter_map(|t| t.parse().ok()).collect();
                    if vals.len() >= 3 {
                        mat.kd = [vals[0], vals[1], vals[2]];
                    }
                }
            }
            "Ke" => {
                if let Some(mat) = active.as_ref().and_then(|k| out.get_mut(k)) {
                    let vals: Vec<f32> = tokens.filter_map(|t| t.parse().ok()).collect();
                    if vals.len() >= 3 {
                        mat.ke = [vals[0], vals[1], vals[2]];
                    }
                }
            }
            "Pr" => {
                if let Some(mat) = active.as_ref().and_then(|k| out.get_mut(k)) {
                    if let Some(v) = tokens.next().and_then(|t| t.parse::<f32>().ok()) {
                        mat.roughness = v.clamp(0.04, 1.0);
                    }
                }
            }
            "Pm" => {
                if let Some(mat) = active.as_ref().and_then(|k| out.get_mut(k)) {
                    if let Some(v) = tokens.next().and_then(|t| t.parse::<f32>().ok()) {
                        mat.metallic = v.clamp(0.0, 1.0);
                    }
                }
            }
            "Ns" => {
                if let Some(mat) = active.as_ref().and_then(|k| out.get_mut(k)) {
                    if let Some(ns) = tokens.next().and_then(|t| t.parse::<f32>().ok()) {
                        mat.roughness = (2.0 / (ns + 2.0)).sqrt().clamp(0.05, 1.0);
                    }
                }
            }
            "map_Kd" => {
                if let Some(mat) = active.as_ref().and_then(|k| out.get_mut(k)) {
                    let rel = tokens.collect::<Vec<_>>().join(" ");
                    mat.map_kd = Some(resolve_uri_path(base_dir, &rel)?);
                }
            }
            "map_Bump" | "bump" | "norm" => {
                if let Some(mat) = active.as_ref().and_then(|k| out.get_mut(k)) {
                    let rel = tokens.collect::<Vec<_>>().join(" ");
                    mat.map_normal = Some(resolve_uri_path(base_dir, &rel)?);
                }
            }
            "map_Ke" => {
                if let Some(mat) = active.as_ref().and_then(|k| out.get_mut(k)) {
                    let rel = tokens.collect::<Vec<_>>().join(" ");
                    mat.map_emissive = Some(resolve_uri_path(base_dir, &rel)?);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn parse_obj_vertex_tuple(token: &str) -> (i32, i32, i32) {
    let mut parts = token.split('/');
    let p = parts.next().and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
    let vt = parts.next().and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
    let vn = parts.next().and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
    (p, vt, vn)
}

fn resolve_obj_index(idx: i32, len: usize) -> Option<usize> {
    if idx > 0 {
        let u = (idx - 1) as usize;
        (u < len).then_some(u)
    } else if idx < 0 {
        let back = (-idx) as usize;
        len.checked_sub(back)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Image Decoding (100% pure-Rust parallel PNG, JPEG, HDR, TGA, BMP, WebP, EXR, KTX2, BasisU)
// ---------------------------------------------------------------------------

enum PendingImage {
    File(PathBuf),
    Bytes { bytes: Vec<u8>, mime_hint: String },
}

pub fn decode_image_file(path: &Path) -> Result<DecodedImage, String> {
    let bytes = fs::read(path).map_err(|e| format!("read image {}: {e}", path.display()))?;
    let hint = path.extension().and_then(|e| e.to_str());
    decode_image_bytes(&bytes, hint).map_err(|e| format!("{} ({e})", path.display()))
}

pub fn decode_image_bytes(bytes: &[u8], hint: Option<&str>) -> Result<DecodedImage, String> {
    let h = hint.unwrap_or("").to_ascii_lowercase();
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") || h.contains("png") {
        return decode_png_bytes(bytes).map_err(|e| format!("PNG decode error: {e}"));
    }
    if bytes.starts_with(&[0xFF, 0xD8]) || h.contains("jpeg") || h.contains("jpg") {
        return crate::jpeg::decode_jpeg_rgba(bytes)
            .map(|(width, height, rgba)| DecodedImage { width, height, rgba })
            .map_err(|e| format!("JPEG decode error: {e}"));
    }
    if bytes.starts_with(b"#?RADIANCE") || bytes.starts_with(b"#?RGBE") || h.contains("hdr") {
        return decode_hdr_bytes(bytes).map_err(|e| format!("HDR decode error: {e}"));
    }
    if (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
        || h.contains("webp")
    {
        return decode_webp_bytes(bytes);
    }
    if bytes.starts_with(&[0x76, 0x2F, 0x31, 0x01]) || h.contains("exr") {
        return decode_exr_bytes(bytes);
    }
    if bytes.starts_with(b"\xABKTX 20\xBB\r\n\x1A\n") || h.contains("ktx2") {
        return decode_ktx2_bytes(bytes);
    }
    if bytes.starts_with(b"sB") || h.contains("basis") {
        return decode_basisu_bytes(bytes);
    }
    if bytes.starts_with(b"BM") && bytes.len() >= 54 {
        return decode_bmp_bytes(bytes);
    }
    if !bytes.starts_with(b"RIFF") {
        if let Ok(tga) = decode_tga_bytes(bytes) {
            return Ok(tga);
        }
    }
    Err("unsupported image encoding (supported: PNG, JPEG, HDR, TGA, BMP, WebP, OpenEXR, KTX2, BasisU)".to_string())
}

fn decode_one_pending(item: &PendingImage, max_dim: u32) -> Result<DecodedImage, String> {
    let img = match item {
        PendingImage::File(path) => decode_image_file(path)?,
        PendingImage::Bytes { bytes, mime_hint } => {
            decode_image_bytes(bytes, Some(mime_hint.as_str())).map_err(|e| {
                format!("embedded image '{mime_hint}' failed: {e}")
            })?
        }
    };
    Ok(maybe_downsample(img, max_dim))
}

fn decode_images_batch(pending: &[PendingImage], max_dim: u32) -> Result<Vec<DecodedImage>, String> {
    if pending.len() <= 2 {
        return pending
            .iter()
            .map(|item| decode_one_pending(item, max_dim))
            .collect();
    }
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(pending.len());
    let chunk_size = pending.len().div_ceil(workers);
    let mut chunk_results: Vec<Result<Vec<DecodedImage>, String>> = Vec::with_capacity(workers);
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for chunk in pending.chunks(chunk_size) {
            handles.push(scope.spawn(move || -> Result<Vec<DecodedImage>, String> {
                chunk
                    .iter()
                    .map(|item| decode_one_pending(item, max_dim))
                    .collect()
            }));
        }
        for handle in handles {
            chunk_results.push(
                handle
                    .join()
                    .unwrap_or_else(|_| Err("image decoder worker panicked".into())),
            );
        }
    });
    let mut flat = Vec::with_capacity(pending.len());
    for res in chunk_results {
        flat.extend(res?);
    }
    Ok(flat)
}

#[allow(dead_code)]
fn try_decode_native(bytes: &[u8]) -> Option<DecodedImage> {
    decode_image_bytes(bytes, None).ok()
}

pub const MAX_IMAGE_DIM: u32 = 16_384;
pub const MAX_DECODED_IMAGE_BYTES: usize = 1024 * 1024 * 1024; // 1 GiB cap

pub fn validate_image_dimensions(
    codec: &str,
    width: u32,
    height: u32,
    bytes_per_pixel: usize,
) -> Result<usize, String> {
    if width == 0 || height == 0 {
        return Err(format!("{codec} decode error: zero image dimensions"));
    }
    if width > MAX_IMAGE_DIM || height > MAX_IMAGE_DIM {
        return Err(format!(
            "{codec} decode error: dimensions {width}x{height} exceed max {MAX_IMAGE_DIM}"
        ));
    }
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| format!("{codec} decode error: pixel count overflow for {width}x{height}"))?;
    let raw_bytes = pixel_count
        .checked_mul(bytes_per_pixel)
        .ok_or_else(|| format!("{codec} decode error: byte size overflow for {width}x{height}"))?;
    let rgba_bytes = pixel_count
        .checked_mul(4)
        .ok_or_else(|| {
            format!("{codec} decode error: RGBA byte size overflow for {width}x{height}")
        })?;
    if raw_bytes > MAX_DECODED_IMAGE_BYTES || rgba_bytes > MAX_DECODED_IMAGE_BYTES {
        return Err(format!(
            "{codec} decode error: decoded size ({raw_bytes} / {rgba_bytes} bytes) exceeds cap {MAX_DECODED_IMAGE_BYTES}"
        ));
    }
    Ok(pixel_count)
}

fn decode_webp_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return Err("WebP decode error: invalid or truncated WebP header".to_string());
    }
    let decoder = WebPDecoder::new(Cursor::new(bytes))
        .map_err(|e| format!("WebP decode error (invalid/truncated WebP): {e}"))?;
    let (width, height) = decoder.dimensions();
    let _ = validate_image_dimensions("WebP", width, height, 4)?;
    let total_bytes = usize::try_from(decoder.total_bytes())
        .map_err(|_| "WebP decode error: decoded byte size overflows usize".to_string())?;
    if total_bytes > MAX_DECODED_IMAGE_BYTES {
        return Err(format!(
            "WebP decode error: decoded size {total_bytes} exceeds cap {MAX_DECODED_IMAGE_BYTES}"
        ));
    }
    let dyn_img = DynamicImage::from_decoder(decoder)
        .map_err(|e| format!("WebP decode error (corrupt/truncated WebP): {e}"))?;
    let rgba8 = dyn_img.to_rgba8();
    Ok(DecodedImage {
        width: rgba8.width(),
        height: rgba8.height(),
        rgba: rgba8.into_raw(),
    })
}

fn tone_map_linear_to_srgb_u8(c: f32) -> u8 {
    let finite = if c.is_finite() { c.max(0.0) } else { 0.0 };
    let mapped = finite / (1.0 + finite);
    let srgb = if mapped <= 0.0031308 {
        mapped * 12.92
    } else {
        1.055 * mapped.powf(1.0 / 2.4) - 0.055
    };
    (srgb.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn decode_exr_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    if bytes.len() < 8 || !bytes.starts_with(&[0x76, 0x2F, 0x31, 0x01]) {
        return Err("OpenEXR decode error: invalid or truncated EXR header".to_string());
    }
    let decoder = OpenExrDecoder::with_alpha_preference(Cursor::new(bytes), Some(true))
        .map_err(|e| format!("OpenEXR decode error (invalid/truncated EXR): {e}"))?;
    let (width, height) = decoder.dimensions();
    let ct = decoder.color_type();
    let bpp = match ct {
        ColorType::Rgba32F => 16,
        ColorType::Rgb32F => 12,
        other => {
            return Err(format!(
                "OpenEXR decode error: unsupported EXR color type {other:?}"
            ));
        }
    };
    let pixel_count = validate_image_dimensions("OpenEXR", width, height, bpp)?;
    let total_bytes = usize::try_from(decoder.total_bytes())
        .map_err(|_| "OpenEXR decode error: decoded byte size overflows usize".to_string())?;
    if total_bytes > MAX_DECODED_IMAGE_BYTES {
        return Err(format!(
            "OpenEXR decode error: decoded size {total_bytes} exceeds cap {MAX_DECODED_IMAGE_BYTES}"
        ));
    }
    let mut raw = vec![0u8; total_bytes];
    decoder
        .read_image(&mut raw)
        .map_err(|e| format!("OpenEXR decode error (corrupt/truncated EXR): {e}"))?;
    let rgba_bytes = pixel_count
        .checked_mul(4)
        .ok_or_else(|| "OpenEXR decode error: RGBA byte size overflow".to_string())?;
    let mut rgba = Vec::with_capacity(rgba_bytes);
    match ct {
        ColorType::Rgba32F => {
            for px in raw.as_chunks::<16>().0 {
                let r = f32::from_le_bytes(px[0..4].try_into().unwrap());
                let g = f32::from_le_bytes(px[4..8].try_into().unwrap());
                let b = f32::from_le_bytes(px[8..12].try_into().unwrap());
                let a = f32::from_le_bytes(px[12..16].try_into().unwrap());
                let a_u8 = if a.is_finite() {
                    (a.clamp(0.0, 1.0) * 255.0).round() as u8
                } else {
                    255
                };
                rgba.extend_from_slice(&[
                    tone_map_linear_to_srgb_u8(r),
                    tone_map_linear_to_srgb_u8(g),
                    tone_map_linear_to_srgb_u8(b),
                    a_u8,
                ]);
            }
        }
        ColorType::Rgb32F => {
            for px in raw.as_chunks::<12>().0 {
                let r = f32::from_le_bytes(px[0..4].try_into().unwrap());
                let g = f32::from_le_bytes(px[4..8].try_into().unwrap());
                let b = f32::from_le_bytes(px[8..12].try_into().unwrap());
                rgba.extend_from_slice(&[
                    tone_map_linear_to_srgb_u8(r),
                    tone_map_linear_to_srgb_u8(g),
                    tone_map_linear_to_srgb_u8(b),
                    255,
                ]);
            }
        }
        other => {
            return Err(format!(
                "OpenEXR decode error: unsupported EXR color type {other:?}"
            ));
        }
    }
    Ok(DecodedImage {
        width,
        height,
        rgba,
    })
}

const MAX_KTX2_DIM: u32 = MAX_IMAGE_DIM;
const MAX_KTX2_DECODED_BYTES: usize = MAX_DECODED_IMAGE_BYTES;

fn decode_basisu_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    let transcoder = basisu::Transcoder::new(bytes)
        .map_err(|e| format!("BasisU decode error (invalid/truncated BasisU): {e:?}"))?;
    let info = transcoder
        .image_level_info(0)
        .map_err(|e| format!("BasisU level_info error: {e:?}"))?;
    let _ = validate_image_dimensions("BasisU", info.width, info.height, 4)?;
    let rgba = transcoder
        .transcode(0, basisu::TargetFormat::Rgba32, basisu::DecodeFlags::NONE)
        .map_err(|e| format!("BasisU transcode error (corrupt/truncated payload): {e:?}"))?;
    Ok(DecodedImage {
        width: info.width,
        height: info.height,
        rgba,
    })
}

fn decode_ktx2_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    const KTX2_MAGIC: &[u8; 12] = b"\xABKTX 20\xBB\r\n\x1A\n";
    if bytes.len() < 104 || !bytes.starts_with(KTX2_MAGIC) {
        return Err("KTX2 decode error (invalid/truncated KTX2 header)".to_string());
    }

    match ktx2::Reader::new(bytes) {
        Ok(reader) => {
            let header = reader.header();
            let w = header.pixel_width;
            let h = header.pixel_height.max(1);
            if w == 0 || header.pixel_height == 0 {
                return Err("KTX2 decode error: zero pixel dimensions".to_string());
            }
            if w > MAX_KTX2_DIM || h > MAX_KTX2_DIM {
                return Err(format!(
                    "KTX2 decode error: dimensions {w}x{h} exceed max {MAX_KTX2_DIM}"
                ));
            }

            // BasisLZ / UASTC supercompressed KTX2 or unspecified VkFormat -> Basis Universal transcoder
            if header.format.is_none()
                || matches!(
                    header.supercompression_scheme,
                    Some(ktx2::SupercompressionScheme::BasisLZ)
                )
            {
                return decode_basisu_bytes(bytes)
                    .map_err(|e| format!("KTX2 BasisU transcode error: {e}"));
            }

            let level = reader
                .levels()
                .next()
                .ok_or_else(|| "KTX2 decode error (truncated KTX2: missing level 0)".to_string())?;
            if header.supercompression_scheme.is_some() {
                if let Ok(img) = decode_basisu_bytes(bytes) {
                    return Ok(img);
                }
                return Err(format!(
                    "KTX2 decode error: unsupported supercompression scheme {:?}",
                    header.supercompression_scheme
                ));
            }

            let fmt = header.format.expect("checked is_some above");
            decode_ktx2_uncompressed_format(fmt, w, h, level.data)
        }
        Err(reader_err) => {
            // Fallback 1: supercompressed BasisLZ/UASTC KTX2 that basisu can handle directly
            if let Ok(img) = decode_basisu_bytes(bytes) {
                return Ok(img);
            }
            // Fallback 2: minimal uncompressed KTX2 whose header & level-0 index are valid
            // even if DFD padding/length is slightly non-canonical (e.g. minimal fixture writers).
            let vk_format = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
            let w = u32::from_le_bytes(bytes[20..24].try_into().unwrap());
            let h = u32::from_le_bytes(bytes[24..28].try_into().unwrap());
            let supercompression = u32::from_le_bytes(bytes[44..48].try_into().unwrap());
            let level0_off = usize::try_from(u64::from_le_bytes(bytes[80..88].try_into().unwrap())).ok();
            let level0_len = usize::try_from(u64::from_le_bytes(bytes[88..96].try_into().unwrap())).ok();
            if let (Some(level0_off), Some(level0_len)) = (level0_off, level0_len) {
                if supercompression == 0
                    && w > 0
                    && h > 0
                    && w <= MAX_KTX2_DIM
                    && h <= MAX_KTX2_DIM
                    && level0_off >= 104
                    && level0_len > 0
                    && level0_off
                        .checked_add(level0_len)
                        .is_some_and(|end| end <= bytes.len())
                {
                    if let Some(fmt) = ktx2::Format::new(vk_format) {
                        if let Ok(img) = decode_ktx2_uncompressed_format(
                            fmt,
                            w,
                            h,
                            &bytes[level0_off..level0_off + level0_len],
                        ) {
                            return Ok(img);
                        }
                    }
                }
            }
            Err(format!(
                "KTX2 decode error (invalid/truncated KTX2): {reader_err:?}"
            ))
        }
    }
}

fn decode_ktx2_uncompressed_format(
    fmt: ktx2::Format,
    w: u32,
    h: u32,
    data: &[u8],
) -> Result<DecodedImage, String> {
    if w == 0 || h == 0 {
        return Err("KTX2 decode error: zero pixel dimensions".to_string());
    }
    if w > MAX_KTX2_DIM || h > MAX_KTX2_DIM {
        return Err(format!(
            "KTX2 decode error: dimensions {w}x{h} exceed max {MAX_KTX2_DIM}"
        ));
    }
    let px_count = (w as usize)
        .checked_mul(h as usize)
        .ok_or_else(|| "KTX2 decode error: dimension overflow".to_string())?;
    let rgba_bytes = px_count
        .checked_mul(4)
        .ok_or_else(|| "KTX2 decode error: RGBA byte count overflow".to_string())?;
    if rgba_bytes > MAX_KTX2_DECODED_BYTES {
        return Err(format!(
            "KTX2 decode error: decoded size {rgba_bytes} exceeds cap {MAX_KTX2_DECODED_BYTES}"
        ));
    }

    let rgba = match fmt {
        ktx2::Format::R8G8B8A8_UNORM | ktx2::Format::R8G8B8A8_SRGB => {
            let need = px_count
                .checked_mul(4)
                .ok_or_else(|| "KTX2 decode error: RGBA8 byte count overflow".to_string())?;
            if data.len() < need {
                return Err(format!(
                    "KTX2 decode error (truncated RGBA8 payload: {} < {need})",
                    data.len()
                ));
            }
            data[..need].to_vec()
        }
        ktx2::Format::B8G8R8A8_UNORM | ktx2::Format::B8G8R8A8_SRGB => {
            let need = px_count
                .checked_mul(4)
                .ok_or_else(|| "KTX2 decode error: BGRA8 byte count overflow".to_string())?;
            if data.len() < need {
                return Err("KTX2 decode error (truncated BGRA8 payload)".to_string());
            }
            let mut out = Vec::with_capacity(rgba_bytes);
            for px in data[..need].as_chunks::<4>().0 {
                out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
            out
        }
        ktx2::Format::R8G8B8_UNORM | ktx2::Format::R8G8B8_SRGB => {
            let need = px_count
                .checked_mul(3)
                .ok_or_else(|| "KTX2 decode error: RGB8 byte count overflow".to_string())?;
            if data.len() < need {
                return Err("KTX2 decode error (truncated RGB8 payload)".to_string());
            }
            let mut out = Vec::with_capacity(rgba_bytes);
            for px in data[..need].as_chunks::<3>().0 {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        ktx2::Format::R8_UNORM | ktx2::Format::R8_SRGB => {
            if data.len() < px_count {
                return Err("KTX2 decode error (truncated R8 payload)".to_string());
            }
            let mut out = Vec::with_capacity(rgba_bytes);
            for &g in &data[..px_count] {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        ktx2::Format::R8G8_UNORM | ktx2::Format::R8G8_SRGB => {
            let need = px_count
                .checked_mul(2)
                .ok_or_else(|| "KTX2 decode error: RG8 byte count overflow".to_string())?;
            if data.len() < need {
                return Err("KTX2 decode error (truncated RG8 payload)".to_string());
            }
            let mut out = Vec::with_capacity(rgba_bytes);
            for px in data[..need].as_chunks::<2>().0 {
                out.extend_from_slice(&[px[0], px[1], 0, 255]);
            }
            out
        }
        other => {
            return Err(format!("KTX2 decode error: unsupported format {other:?}"));
        }
    };

    Ok(DecodedImage {
        width: w,
        height: h,
        rgba,
    })
}

fn decode_png_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let (png_w, png_h, bpp) = {
        let info = reader.info();
        let bpp = match info.color_type {
            png::ColorType::Rgba => 4,
            png::ColorType::Rgb => 3,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Grayscale | png::ColorType::Indexed => 4,
        };
        (info.width, info.height, bpp)
    };
    let _ = validate_image_dimensions("PNG", png_w, png_h, bpp)?;
    let out_buf_size = reader.output_buffer_size();
    if out_buf_size > MAX_DECODED_IMAGE_BYTES {
        return Err(format!(
            "PNG decode error: output buffer size {out_buf_size} exceeds cap {MAX_DECODED_IMAGE_BYTES}"
        ));
    }
    let mut buf = vec![0u8; out_buf_size];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buf.into_iter().flat_map(|g| [g, g, g, 255]).collect(),
        other => return Err(format!("unsupported PNG color type: {other:?}")),
    };
    Ok(DecodedImage {
        width: info.width,
        height: info.height,
        rgba,
    })
}

fn decode_hdr_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    let decoder = HdrDecoder::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    if decoder.color_type() != ColorType::Rgb32F {
        return Err("expected Rgb32F HDR image".into());
    }
    let (width, height) = decoder.dimensions();
    let pixel_count = validate_image_dimensions("HDR", width, height, 12)?;
    let total_bytes = usize::try_from(decoder.total_bytes())
        .map_err(|_| "HDR decode error: decoded byte size overflows usize".to_string())?;
    if total_bytes > MAX_DECODED_IMAGE_BYTES {
        return Err(format!(
            "HDR decode error: decoded size {total_bytes} exceeds cap {MAX_DECODED_IMAGE_BYTES}"
        ));
    }
    let mut raw = vec![0u8; total_bytes];
    decoder.read_image(&mut raw).map_err(|e| e.to_string())?;
    let rgba_bytes = pixel_count
        .checked_mul(4)
        .ok_or_else(|| "HDR decode error: RGBA byte size overflow".to_string())?;
    let mut rgba = Vec::with_capacity(rgba_bytes);
    for chunk in raw.as_chunks::<12>().0 {
        let r = f32::from_le_bytes(chunk[0..4].try_into().unwrap());
        let g = f32::from_le_bytes(chunk[4..8].try_into().unwrap());
        let b = f32::from_le_bytes(chunk[8..12].try_into().unwrap());
        let tone = |c: f32| {
            let mapped = c.max(0.0) / (1.0 + c.max(0.0));
            let srgb = if mapped <= 0.0031308 {
                mapped * 12.92
            } else {
                1.055 * mapped.powf(1.0 / 2.4) - 0.055
            };
            (srgb.clamp(0.0, 1.0) * 255.0).round() as u8
        };
        rgba.extend_from_slice(&[tone(r), tone(g), tone(b), 255]);
    }
    Ok(DecodedImage { width, height, rgba })
}

pub fn decode_tga_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    if bytes.len() < 18 {
        return Err("TGA header too short".into());
    }
    let id_len = bytes[0] as usize;
    let color_map_type = bytes[1];
    let image_type = bytes[2];
    if color_map_type != 0 || !matches!(image_type, 2 | 3 | 10 | 11) {
        return Err("unsupported TGA image type".into());
    }
    let width = u16::from_le_bytes([bytes[12], bytes[13]]) as usize;
    let height = u16::from_le_bytes([bytes[14], bytes[15]]) as usize;
    let bpp = bytes[16] as usize;
    let descriptor = bytes[17];
    if !matches!(bpp, 8 | 24 | 32) {
        return Err("invalid TGA bit depth".into());
    }
    let bytes_per_px = bpp / 8;
    let pixel_count = validate_image_dimensions("TGA", width as u32, height as u32, bytes_per_px)?;
    let needed = pixel_count
        .checked_mul(bytes_per_px)
        .ok_or("TGA pixel buffer overflow")?;
    let mut offset = 18 + id_len;
    if offset >= bytes.len() {
        return Err("truncated TGA pixel data".into());
    }
    let mut raw;
    if image_type == 2 || image_type == 3 {
        let end = offset.checked_add(needed).ok_or("TGA overflow")?;
        let slice = bytes.get(offset..end).ok_or("truncated uncompressed TGA")?;
        raw = Vec::with_capacity(needed);
        raw.extend_from_slice(slice);
    } else {
        raw = Vec::with_capacity(needed.min(4 * 1024 * 1024));
        while raw.len() < needed {
            let header = *bytes.get(offset).ok_or("truncated RLE TGA packet")?;
            offset += 1;
            let count = (header & 0x7F) as usize + 1;
            if header & 0x80 != 0 {
                let end = offset.checked_add(bytes_per_px).ok_or("TGA RLE overflow")?;
                let px = bytes.get(offset..end).ok_or("truncated RLE TGA pixel")?;
                offset = end;
                for _ in 0..count {
                    raw.extend_from_slice(px);
                    if raw.len() >= needed {
                        break;
                    }
                }
            } else {
                let packet_bytes = count.checked_mul(bytes_per_px).ok_or("TGA RLE overflow")?;
                let end = offset.checked_add(packet_bytes).ok_or("TGA RLE overflow")?;
                let slice = bytes.get(offset..end).ok_or("truncated raw TGA packet")?;
                offset = end;
                raw.extend_from_slice(slice);
            }
        }
    }

    let top_origin = (descriptor & 0x20) != 0;
    let rgba_bytes = pixel_count.checked_mul(4).ok_or("TGA RGBA overflow")?;
    let mut rgba = vec![255u8; rgba_bytes];
    for y in 0..height {
        let src_y = if top_origin { y } else { height - 1 - y };
        for x in 0..width {
            let src = (src_y * width + x) * bytes_per_px;
            let dst = (y * width + x) * 4;
            match bytes_per_px {
                1 => {
                    let g = raw[src];
                    rgba[dst..dst + 4].copy_from_slice(&[g, g, g, 255]);
                }
                3 => rgba[dst..dst + 4].copy_from_slice(&[raw[src + 2], raw[src + 1], raw[src], 255]),
                4 => rgba[dst..dst + 4].copy_from_slice(&[raw[src + 2], raw[src + 1], raw[src], raw[src + 3]]),
                _ => unreachable!(),
            }
        }
    }
    Ok(DecodedImage {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

pub fn decode_bmp_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    if bytes.len() < 54 || &bytes[0..2] != b"BM" {
        return Err("invalid BMP header".into());
    }
    let pixel_offset = u32::from_le_bytes(bytes[10..14].try_into().unwrap()) as usize;
    let width = i32::from_le_bytes(bytes[18..22].try_into().unwrap());
    let height_raw = i32::from_le_bytes(bytes[22..26].try_into().unwrap());
    let bpp = u16::from_le_bytes(bytes[28..30].try_into().unwrap()) as usize;
    let compression = u32::from_le_bytes(bytes[30..34].try_into().unwrap());
    if width <= 0 || height_raw == 0 || !matches!(bpp, 24 | 32) || (compression != 0 && compression != 3) {
        return Err("unsupported BMP format (need uncompressed 24/32-bit)".into());
    }
    let w_u32 = width as u32;
    let h_u32 = height_raw.unsigned_abs();
    if w_u32 > MAX_IMAGE_DIM || h_u32 > MAX_IMAGE_DIM {
        return Err(format!(
            "BMP decode error: dimensions {w_u32}x{h_u32} exceed max {MAX_IMAGE_DIM}"
        ));
    }
    let w = w_u32 as usize;
    let h = h_u32 as usize;
    let top_down = height_raw < 0;
    let row_bits = w
        .checked_mul(bpp)
        .ok_or_else(|| "BMP decode error: row bit width overflow".to_string())?;
    let stride = (row_bits
        .checked_add(31)
        .ok_or_else(|| "BMP decode error: stride overflow".to_string())?
        / 32)
        .checked_mul(4)
        .ok_or_else(|| "BMP decode error: stride byte overflow".to_string())?;
    let required_bytes = h
        .checked_mul(stride)
        .ok_or_else(|| "BMP decode error: pixel buffer size overflow".to_string())?;
    let pixel_count = w
        .checked_mul(h)
        .ok_or_else(|| "BMP decode error: pixel count overflow".to_string())?;
    let decoded_bytes = pixel_count
        .checked_mul(4)
        .ok_or_else(|| "BMP decode error: decoded RGBA size overflow".to_string())?;
    if decoded_bytes > MAX_DECODED_IMAGE_BYTES {
        return Err(format!(
            "BMP decode error: decoded size {decoded_bytes} exceeds cap {MAX_DECODED_IMAGE_BYTES}"
        ));
    }
    if !pixel_offset
        .checked_add(required_bytes)
        .is_some_and(|end| end <= bytes.len())
    {
        return Err("truncated BMP pixels".into());
    }
    let bytes_per_px = bpp / 8;
    let mut rgba = vec![255u8; decoded_bytes];
    for y in 0..h {
        let src_y = if top_down { y } else { h - 1 - y };
        let row_start = pixel_offset
            .checked_add(src_y.checked_mul(stride).ok_or("BMP row offset overflow")?)
            .ok_or("BMP row start overflow")?;
        for x in 0..w {
            let s = row_start
                .checked_add(x.checked_mul(bytes_per_px).ok_or("BMP pixel offset overflow")?)
                .ok_or("BMP pixel index overflow")?;
            let px = bytes.get(s..s + bytes_per_px).ok_or("truncated BMP pixels")?;
            let d = (y * w + x) * 4;
            rgba[d] = px[2];
            rgba[d + 1] = px[1];
            rgba[d + 2] = px[0];
            rgba[d + 3] = if bytes_per_px == 4 { px[3] } else { 255 };
        }
    }
    Ok(DecodedImage {
        width: w_u32,
        height: h_u32,
        rgba,
    })
}

fn maybe_downsample(img: DecodedImage, max_dim: u32) -> DecodedImage {
    if max_dim == 0 || img.width.max(img.height) <= max_dim {
        return img;
    }
    let scale = max_dim as f32 / img.width.max(img.height) as f32;
    let new_w = ((img.width as f32 * scale).round() as u32).max(1);
    let new_h = ((img.height as f32 * scale).round() as u32).max(1);
    let mut out = Vec::with_capacity((new_w * new_h * 4) as usize);
    for y in 0..new_h {
        let sy = ((y as f32 + 0.5) / new_h as f32 * img.height as f32).floor() as u32;
        let sy = sy.min(img.height - 1);
        for x in 0..new_w {
            let sx = ((x as f32 + 0.5) / new_w as f32 * img.width as f32).floor() as u32;
            let sx = sx.min(img.width - 1);
            let idx = ((sy * img.width + sx) * 4) as usize;
            out.extend_from_slice(&img.rgba[idx..idx + 4]);
        }
    }
    DecodedImage {
        width: new_w,
        height: new_h,
        rgba: out,
    }
}

// ---------------------------------------------------------------------------
// Geometry Helpers (Normals, Tangents, Bounds, Normalization, UV Sphere)
// ---------------------------------------------------------------------------

fn compute_smooth_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut accum = vec![Vec3::ZERO; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let p0 = Vec3::from_array(positions[i0]);
        let p1 = Vec3::from_array(positions[i1]);
        let p2 = Vec3::from_array(positions[i2]);
        let n = (p1 - p0).cross(p2 - p0);
        accum[i0] += n;
        accum[i1] += n;
        accum[i2] += n;
    }
    accum
        .into_iter()
        .map(|n| n.try_normalize().unwrap_or(Vec3::Y).to_array())
        .collect()
}

fn compute_tangents(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> Vec<[f32; 4]> {
    let mut tan1 = vec![Vec3::ZERO; positions.len()];
    let mut tan2 = vec![Vec3::ZERO; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let p0 = Vec3::from_array(positions[i0]);
        let p1 = Vec3::from_array(positions[i1]);
        let p2 = Vec3::from_array(positions[i2]);
        let w0 = Vec2::from_array(uvs[i0]);
        let w1 = Vec2::from_array(uvs[i1]);
        let w2 = Vec2::from_array(uvs[i2]);
        let e1 = p1 - p0;
        let e2 = p2 - p0;
        let d1 = w1 - w0;
        let d2 = w2 - w0;
        let det = d1.x * d2.y - d1.y * d2.x;
        if det.abs() < 1e-12 {
            continue;
        }
        let r = 1.0 / det;
        let sdir = (e1 * d2.y - e2 * d1.y) * r;
        let tdir = (e2 * d1.x - e1 * d2.x) * r;
        tan1[i0] += sdir;
        tan1[i1] += sdir;
        tan1[i2] += sdir;
        tan2[i0] += tdir;
        tan2[i1] += tdir;
        tan2[i2] += tdir;
    }
    normals
        .iter()
        .enumerate()
        .map(|(i, n_arr)| {
            let n = Vec3::from_array(*n_arr).try_normalize().unwrap_or(Vec3::Y);
            let t = tan1[i];
            let ortho = (t - n * n.dot(t)).try_normalize().unwrap_or_else(|| {
                let axis = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Z };
                n.cross(axis).normalize()
            });
            let sign = if n.cross(t).dot(tan2[i]) < 0.0 { -1.0 } else { 1.0 };
            [ortho.x, ortho.y, ortho.z, sign]
        })
        .collect()
}

fn sanitize_tangents(normals: &[[f32; 3]], raw: &[[f32; 4]]) -> Vec<[f32; 4]> {
    normals
        .iter()
        .zip(raw)
        .map(|(n_arr, t_arr)| {
            let n = Vec3::from_array(*n_arr).try_normalize().unwrap_or(Vec3::Y);
            let t = Vec3::new(t_arr[0], t_arr[1], t_arr[2]);
            let ortho = (t - n * n.dot(t)).try_normalize().unwrap_or_else(|| {
                let axis = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Z };
                n.cross(axis).normalize()
            });
            let w = if t_arr[3] < 0.0 { -1.0 } else { 1.0 };
            Vec4::new(ortho.x, ortho.y, ortho.z, w).to_array()
        })
        .collect()
}

fn compute_scene_stats(parts: &[ImportedPart]) -> ([f32; 3], [f32; 3], usize, usize) {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut verts = 0usize;
    let mut tris = 0usize;
    for part in parts {
        verts += part.mesh.vertices.len();
        tris += part.mesh.indices.len() / 3;
        for v in &part.mesh.vertices {
            let p = Vec3::from_array(v.position);
            min = min.min(p);
            max = max.max(p);
        }
    }
    if !min.is_finite() {
        min = Vec3::ZERO;
        max = Vec3::ZERO;
    }
    (min.to_array(), max.to_array(), verts, tris)
}

fn normalize_or_scale_parts(parts: &mut [&mut ImportedPart], options: &ImportOptions) {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for p in parts.iter() {
        for v in &p.mesh.vertices {
            let pt = Vec3::from_array(v.position);
            min = min.min(pt);
            max = max.max(pt);
        }
    }
    if !min.is_finite() {
        return;
    }
    let scale = if let Some(target_extent) = options.normalize_extent {
        let extent = (max - min).max_element().max(1e-4);
        (target_extent / extent) * options.scale
    } else {
        options.scale
    };
    let offset = if options.normalize_extent.is_some() {
        Vec3::new(-(min.x + max.x) * 0.5, -min.y, -(min.z + max.z) * 0.5)
    } else {
        Vec3::ZERO
    };
    if (scale - 1.0).abs() < 1e-6 && offset == Vec3::ZERO {
        return;
    }
    for part in parts.iter_mut() {
        for v in &mut part.mesh.vertices {
            let pt = (Vec3::from_array(v.position) + offset) * scale;
            v.position = pt.to_array();
        }
    }
}

fn build_uv_sphere(seg_u: usize, seg_v: usize, radius: f32) -> (IndexedMesh, Vec<[f32; 2]>, Vec<[f32; 4]>) {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for iy in 0..=seg_v {
        let v = iy as f32 / seg_v as f32;
        let phi = v * std::f32::consts::PI;
        for ix in 0..=seg_u {
            let u = ix as f32 / seg_u as f32;
            let theta = u * std::f32::consts::TAU;
            let n = Vec3::new(phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin());
            positions.push((n * radius + Vec3::new(0.0, radius, 0.0)).to_array());
            normals.push(n.to_array());
            uvs.push([u, v]);
        }
    }
    for iy in 0..seg_v {
        for ix in 0..seg_u {
            let a = (iy * (seg_u + 1) + ix) as u32;
            let b = a + (seg_u + 1) as u32;
            indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    let tangents = compute_tangents(&positions, &normals, &uvs, &indices);
    let vertices = positions
        .into_iter()
        .zip(normals)
        .map(|(position, normal)| Vertex { position, normal })
        .collect();
    (
        IndexedMesh {
            vertices,
            indices,
            emission: [0.0; 3],
        },
        uvs,
        tangents,
    )
}

fn linear_rgba_to_srgb_bytes(f: [f32; 4]) -> [u8; 4] {
    let to_srgb = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.0031308 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round() as u8
    };
    [to_srgb(f[0]), to_srgb(f[1]), to_srgb(f[2]), (f[3].clamp(0.0, 1.0) * 255.0).round() as u8]
}

fn percent_decode_uri(uri: &str) -> Result<String, String> {
    let bytes = uri.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(format!("invalid percent-encoding in URI '{uri}'"));
            }
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            let (Some(hi), Some(lo)) = (hi, lo) else {
                return Err(format!("invalid percent-encoding in URI '{uri}'"));
            };
            let decoded_byte = ((hi << 4) | lo) as u8;
            if decoded_byte == 0 {
                return Err(format!("null byte not allowed in URI '{uri}'"));
            }
            out.push(decoded_byte);
            i += 3;
        } else if bytes[i] == 0 {
            return Err(format!("null byte not allowed in URI '{uri}'"));
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| format!("non-UTF-8 percent-encoded URI '{uri}'"))
}

fn resolve_uri_path(base_dir: &Path, uri: &str) -> Result<PathBuf, String> {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return Err("empty external URI is not allowed".to_string());
    }
    if trimmed.starts_with("data:") || trimmed.contains("://") {
        return Err(format!("unsupported URI scheme in external path '{uri}'"));
    }
    let decoded = percent_decode_uri(trimmed)?;
    if decoded.trim().is_empty() {
        return Err("empty decoded URI is not allowed".to_string());
    }
    if decoded.starts_with("data:") || decoded.contains("://") {
        return Err(format!("unsupported URI scheme in external path '{uri}'"));
    }
    // Platform-independent lexical checks (the same verdict on Windows, Linux and macOS):
    // checked on both the raw and the percent-decoded form.
    for candidate in [trimmed, decoded.as_str()] {
        if candidate.contains('\\') {
            return Err(format!("backslash not allowed in external URI '{uri}'"));
        }
        if candidate.starts_with('/') {
            return Err(format!("absolute path denied in external URI '{uri}'"));
        }
        // A colon in the first path segment is a URI scheme or drive-letter prefix (`C:`, `file:`).
        if candidate.split('/').next().is_some_and(|seg| seg.contains(':')) {
            return Err(format!(
                "scheme or drive-letter prefix denied in external URI '{uri}'"
            ));
        }
    }
    if decoded.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(format!(
            "path traversal ('..') denied in external URI '{uri}'"
        ));
    }
    let rel = Path::new(&decoded);
    if rel.is_absolute() {
        return Err(format!("absolute path denied in external URI '{uri}'"));
    }
    for comp in rel.components() {
        match comp {
            std::path::Component::ParentDir => {
                return Err(format!(
                    "path traversal ('..') denied in external URI '{uri}'"
                ));
            }
            std::path::Component::RootDir | std::path::Component::Prefix(_) => {
                return Err(format!(
                    "absolute/drive-prefixed path denied in external URI '{uri}'"
                ));
            }
            std::path::Component::CurDir | std::path::Component::Normal(_) => {}
        }
    }

    let eff_base = if base_dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        base_dir
    };
    let joined = eff_base.join(rel);
    if eff_base.exists() {
        let canon_base = fs::canonicalize(eff_base)
            .map_err(|e| format!("failed to canonicalize base dir '{}': {e}", eff_base.display()))?;
        if joined.exists() {
            let canon_target = fs::canonicalize(&joined).map_err(|e| {
                format!("failed to canonicalize URI target '{}': {e}", joined.display())
            })?;
            if !canon_target.starts_with(&canon_base) {
                return Err(format!(
                    "path traversal denied: URI '{uri}' resolves outside '{}'",
                    eff_base.display()
                ));
            }
        } else {
            let mut ancestor = joined.parent();
            while let Some(dir) = ancestor {
                if dir.as_os_str().is_empty() {
                    let canon_dot = fs::canonicalize(Path::new("."))
                        .map_err(|e| format!("failed to canonicalize base dir '.': {e}"))?;
                    if !canon_dot.starts_with(&canon_base) {
                        return Err(format!(
                            "path traversal denied: URI '{uri}' escapes '{}'",
                            eff_base.display()
                        ));
                    }
                    break;
                }
                if dir.exists() {
                    let canon_dir = fs::canonicalize(dir).map_err(|e| {
                        format!("failed to canonicalize URI parent '{}': {e}", dir.display())
                    })?;
                    if !canon_dir.starts_with(&canon_base) {
                        return Err(format!(
                            "path traversal denied: URI '{uri}' escapes '{}'",
                            eff_base.display()
                        ));
                    }
                    break;
                }
                ancestor = dir.parent();
            }
        }
    }
    Ok(joined)
}

fn decode_data_uri(uri: &str) -> Result<Option<Vec<u8>>, String> {
    let Some(rest) = uri.strip_prefix("data:") else {
        return Ok(None);
    };
    let Some((meta, payload)) = rest.split_once(',') else {
        return Err("malformed data: URI in glTF".into());
    };
    if !meta.contains(";base64") {
        return Err("unsupported non-base64 data: URI in glTF".into());
    }
    decode_base64(payload).map(Some)
}

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut val = 0u32;
    let mut bits = -8i32;
    for &b in input.as_bytes() {
        let d = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return Err("invalid base64 character in data URI".into()),
        };
        val = (val << 6) | d;
        bits += 6;
        if bits >= 0 {
            out.push(((val >> bits) & 0xFF) as u8);
            bits -= 8;
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Pure-Rust ASCII FBX, Binary/ASCII STL, and ASCII PLY Loaders
// ---------------------------------------------------------------------------

fn load_fbx_ascii(path: &Path, options: &ImportOptions) -> Result<ImportedScene, String> {
    let raw = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if raw.starts_with(b"Kaydara FBX Binary") {
        return Err(format!(
            "binary FBX '{}' is not directly parsed; export legally as glTF/GLB or ASCII FBX from Blender/Unity/Unreal",
            path.display()
        ));
    }
    let text = String::from_utf8(raw)
        .map_err(|_| format!("FBX file '{}' is not valid UTF-8 ASCII FBX", path.display()))?;

    let mut conversions = Vec::new();
    let unit_scale = if text.contains("UnitScaleFactor") && text.contains(",1") {
        0.01f32
    } else {
        1.0f32
    };

    // Extract optional diffuse color from Material block (`P: "DiffuseColor", "Color", "", "A", r, g, b`).
    let mut diffuse_rgb = [0.78f32, 0.78, 0.80];
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.contains("\"DiffuseColor\"") {
            let nums: Vec<f32> = trimmed
                .split(',')
                .filter_map(|tok| tok.trim().parse::<f32>().ok())
                .collect();
            if nums.len() >= 3 {
                let n = nums.len();
                diffuse_rgb = [
                    nums[n - 3].clamp(0.0, 1.0),
                    nums[n - 2].clamp(0.0, 1.0),
                    nums[n - 1].clamp(0.0, 1.0),
                ];
                break;
            }
        }
    }

    let extract_fbx_array = |section: &str, key: &str| -> Vec<f64> {
        let Some(pos) = section.find(key) else {
            return Vec::new();
        };
        let rest = &section[pos + key.len()..];
        let Some(a_pos) = rest.find("a:") else {
            return Vec::new();
        };
        let after_a = &rest[a_pos + 2..];
        let end = after_a.find('}').unwrap_or(after_a.len());
        after_a[..end]
            .split(|c: char| c == ',' || c.is_ascii_whitespace())
            .filter_map(|tok| tok.trim().parse::<f64>().ok())
            .collect()
    };

    let mut parts: Vec<ImportedPart> = Vec::new();
    let mut images = vec![
        DecodedImage {
            width: 2,
            height: 2,
            rgba: linear_rgba_to_srgb_bytes([diffuse_rgb[0], diffuse_rgb[1], diffuse_rgb[2], 1.0])
                .repeat(4),
        },
        DecodedImage {
            width: 2,
            height: 2,
            rgba: [255, 140, 16, 255].repeat(4),
        },
    ];

    let sections: Vec<&str> = text.split("Geometry:").collect();
    let geo_slices: Vec<&str> = if sections.len() > 1 {
        sections.into_iter().skip(1).collect()
    } else {
        vec![text.as_str()]
    };

    for (g_idx, section) in geo_slices.into_iter().enumerate() {
        let raw_verts = extract_fbx_array(section, "Vertices:");
        let raw_polys = extract_fbx_array(section, "PolygonVertexIndex:");
        if raw_verts.len() < 9 || raw_polys.len() < 3 {
            continue;
        }
        let mut positions: Vec<[f32; 3]> = raw_verts
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| {
                [
                    c[0] as f32 * unit_scale,
                    c[1] as f32 * unit_scale,
                    c[2] as f32 * unit_scale,
                ]
            })
            .collect();
        let mut indices = Vec::new();
        let mut poly: Vec<u32> = Vec::new();
        for &raw_i in &raw_polys {
            let idx_i = raw_i as i64;
            let (actual, end_poly) = if idx_i < 0 {
                ((!idx_i) as u32, true)
            } else {
                (idx_i as u32, false)
            };
            if (actual as usize) < positions.len() {
                poly.push(actual);
            }
            if end_poly {
                if poly.len() >= 3 {
                    for k in 1..poly.len() - 1 {
                        indices.push(poly[0]);
                        indices.push(poly[k]);
                        indices.push(poly[k + 1]);
                    }
                }
                poly.clear();
            }
        }
        if indices.is_empty() {
            continue;
        }
        // Auto-convert cm->m if unscaled mesh extent is huge (> 50 units) and UnitScaleFactor wasn't detected.
        if (unit_scale - 1.0).abs() < 1e-4 {
            let mut max_abs = 0.0f32;
            for p in &positions {
                max_abs = max_abs.max(p[0].abs()).max(p[1].abs()).max(p[2].abs());
            }
            if max_abs > 50.0 {
                for p in &mut positions {
                    p[0] *= 0.01;
                    p[1] *= 0.01;
                    p[2] *= 0.01;
                }
                conversions.push("fbx_cm_to_meters".into());
            }
        } else {
            conversions.push("fbx_unit_scale_cm_to_meters".into());
        }

        let normals = compute_smooth_normals(&positions, &indices);
        let uvs = vec![[0.0f32, 0.0]; positions.len()];
        let vertices = positions
            .into_iter()
            .zip(normals)
            .map(|(position, normal)| Vertex { position, normal })
            .collect();
        parts.push(ImportedPart {
            name: format!("fbx_geo_{g_idx}"),
            mesh: IndexedMesh {
                vertices,
                indices,
                emission: [0.0; 3],
            },
            texcoords: uvs,
            tangents: Vec::new(),
            base_color: Some(0),
            metallic_roughness: Some(1),
            emissive: None,
            normal: None,
            occlusion: None,
            normal_scale: 1.0,
            alpha_cutoff: 0.0,
            double_sided: false,
            alpha_blend: false,
            base_color_factor: [1.0; 3],
            metallic_factor: 0.0,
            roughness_factor: 0.85,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            bind_vertices: Vec::new(),
            node_name: None,
            mesh_name: None,
        });
    }

    if parts.is_empty() {
        return Err(format!("no valid Geometry blocks found in ASCII FBX {}", path.display()));
    }
    conversions.extend(apply_channel_conventions(&mut images, &parts, options));
    let mut part_refs: Vec<&mut ImportedPart> = parts.iter_mut().collect();
    normalize_or_scale_parts(&mut part_refs, options);
    let (bounds_min, bounds_max, total_vertices, total_triangles) = compute_scene_stats(&parts);
    Ok(ImportedScene {
        source_path: path.display().to_string(),
        format: "fbx_ascii".into(),
        convention: options.convention,
        images,
        parts,
        bounds_min,
        bounds_max,
        total_vertices,
        total_triangles,
        conversions_applied: conversions,
        skeleton_joints: Vec::new(),
        animations: Vec::new(),
        morph_target_count: 0,
        morph_target_names: Vec::new(),
        morph_target_sets: Vec::new(),
    })
}

fn load_stl(path: &Path, options: &ImportOptions) -> Result<ImportedScene, String> {
    let raw = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();

    let is_binary = raw.len() >= 84 && {
        let tri_count = u32::from_le_bytes([raw[80], raw[81], raw[82], raw[83]]) as usize;
        84usize.checked_add(tri_count.saturating_mul(50)) == Some(raw.len()) && tri_count > 0
    };

    if is_binary {
        let tri_count = u32::from_le_bytes([raw[80], raw[81], raw[82], raw[83]]) as usize;
        positions.reserve(tri_count * 3);
        normals.reserve(tri_count * 3);
        indices.reserve(tri_count * 3);
        let read_f32 = |off: usize| -> f32 {
            f32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]])
        };
        for t in 0..tri_count {
            let base = 84 + t * 50;
            let fn_v = Vec3::new(read_f32(base), read_f32(base + 4), read_f32(base + 8));
            let v0 = Vec3::new(read_f32(base + 12), read_f32(base + 16), read_f32(base + 20));
            let v1 = Vec3::new(read_f32(base + 24), read_f32(base + 28), read_f32(base + 32));
            let v2 = Vec3::new(read_f32(base + 36), read_f32(base + 40), read_f32(base + 44));
            let n = fn_v
                .try_normalize()
                .or_else(|| (v1 - v0).cross(v2 - v0).try_normalize())
                .unwrap_or(Vec3::Y)
                .to_array();
            let start = positions.len() as u32;
            positions.extend_from_slice(&[v0.to_array(), v1.to_array(), v2.to_array()]);
            normals.extend_from_slice(&[n, n, n]);
            indices.extend_from_slice(&[start, start + 1, start + 2]);
        }
    } else {
        let text = String::from_utf8(raw)
            .map_err(|_| format!("STL file '{}' is neither valid binary nor ASCII STL", path.display()))?;
        let mut cur_normal = Vec3::Y;
        let mut tri_verts: Vec<[f32; 3]> = Vec::new();
        for line in text.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("facet normal") {
                let nums: Vec<f32> = rest
                    .split_whitespace()
                    .filter_map(|s| s.parse().ok())
                    .collect();
                if nums.len() >= 3 {
                    cur_normal = Vec3::new(nums[0], nums[1], nums[2])
                        .try_normalize()
                        .unwrap_or(Vec3::Y);
                }
                tri_verts.clear();
            } else if let Some(rest) = t.strip_prefix("vertex") {
                let nums: Vec<f32> = rest
                    .split_whitespace()
                    .filter_map(|s| s.parse().ok())
                    .collect();
                if nums.len() >= 3 {
                    tri_verts.push([nums[0], nums[1], nums[2]]);
                }
            } else if t.starts_with("endfacet") && tri_verts.len() >= 3 {
                let n = cur_normal.to_array();
                let start = positions.len() as u32;
                positions.extend_from_slice(&tri_verts[..3]);
                normals.extend_from_slice(&[n, n, n]);
                indices.extend_from_slice(&[start, start + 1, start + 2]);
                tri_verts.clear();
            }
        }
    }

    if indices.is_empty() {
        return Err(format!("no triangles parsed from STL {}", path.display()));
    }
    let uvs = vec![[0.0f32, 0.0]; positions.len()];
    let vertices = positions
        .into_iter()
        .zip(normals)
        .map(|(position, normal)| Vertex { position, normal })
        .collect();
    let mut images = vec![
        DecodedImage {
            width: 2,
            height: 2,
            rgba: [215, 220, 228, 255].repeat(4),
        },
        DecodedImage {
            width: 2,
            height: 2,
            rgba: [255, 115, 48, 255].repeat(4),
        },
    ];
    let mut parts = vec![ImportedPart {
        name: path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("stl_mesh")
            .to_string(),
        mesh: IndexedMesh {
            vertices,
            indices,
            emission: [0.0; 3],
        },
        texcoords: uvs,
        tangents: Vec::new(),
        base_color: Some(0),
        metallic_roughness: Some(1),
        emissive: None,
        normal: None,
        occlusion: None,
        normal_scale: 1.0,
        alpha_cutoff: 0.0,
        double_sided: false,
        alpha_blend: false,
        base_color_factor: [1.0; 3],
        metallic_factor: 0.0,
        roughness_factor: 0.85,
        skin_joints: Vec::new(),
        skin_weights: Vec::new(),
        bind_vertices: Vec::new(),
        node_name: None,
        mesh_name: None,
    }];
    let conversions_applied = apply_channel_conventions(&mut images, &parts, options);
    let mut part_refs: Vec<&mut ImportedPart> = parts.iter_mut().collect();
    normalize_or_scale_parts(&mut part_refs, options);
    let (bounds_min, bounds_max, total_vertices, total_triangles) = compute_scene_stats(&parts);
    Ok(ImportedScene {
        source_path: path.display().to_string(),
        format: if is_binary { "stl_binary" } else { "stl_ascii" }.into(),
        convention: options.convention,
        images,
        parts,
        bounds_min,
        bounds_max,
        total_vertices,
        total_triangles,
        conversions_applied,
        skeleton_joints: Vec::new(),
        animations: Vec::new(),
        morph_target_count: 0,
        morph_target_names: Vec::new(),
        morph_target_sets: Vec::new(),
    })
}

fn load_ply(path: &Path, options: &ImportOptions) -> Result<ImportedScene, String> {
    const MAX_PLY_ELEMENTS: usize = 10_000_000;
    const MIN_PLY_LINE_BYTES: usize = 4;

    let text = fs::read_to_string(path).map_err(|e| format!("read PLY {}: {e}", path.display()))?;
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("ply") {
        return Err(format!("'{}' is not a valid PLY file", path.display()));
    }
    let mut vertex_count = 0usize;
    let mut face_count = 0usize;
    let mut in_vertex_elem = false;
    let mut props: Vec<String> = Vec::new();
    let mut ascii = false;
    let mut saw_end_header = false;
    let mut payload_start = 0usize;
    for line in lines.by_ref() {
        let t = line.trim();
        if t == "end_header" {
            saw_end_header = true;
            let line_off = (line.as_ptr() as usize).saturating_sub(text.as_ptr() as usize);
            payload_start = line_off.saturating_add(line.len());
            break;
        }
        let toks: Vec<&str> = t.split_whitespace().collect();
        match toks.as_slice() {
            ["format", "ascii", ..] => ascii = true,
            ["element", "vertex", n] => {
                vertex_count = n
                    .parse()
                    .map_err(|_| format!("invalid PLY vertex count '{n}'"))?;
                in_vertex_elem = true;
            }
            ["element", "face", n] => {
                face_count = n
                    .parse()
                    .map_err(|_| format!("invalid PLY face count '{n}'"))?;
                in_vertex_elem = false;
            }
            ["element", ..] => in_vertex_elem = false,
            ["property", _, name] if in_vertex_elem => props.push((*name).to_string()),
            _ => {}
        }
    }
    if !saw_end_header {
        return Err(format!("PLY '{}' missing end_header", path.display()));
    }
    if !ascii {
        return Err(format!(
            "binary PLY '{}' is not supported; export as ASCII PLY or glTF/GLB",
            path.display()
        ));
    }
    if vertex_count > MAX_PLY_ELEMENTS || face_count > MAX_PLY_ELEMENTS {
        return Err(format!(
            "PLY element counts (vertices={vertex_count}, faces={face_count}) exceed max {MAX_PLY_ELEMENTS}"
        ));
    }
    let remaining_bytes = text.len().saturating_sub(payload_start);
    let max_possible_lines = remaining_bytes.saturating_add(1) / MIN_PLY_LINE_BYTES;
    let total_elements = vertex_count
        .checked_add(face_count)
        .ok_or_else(|| "PLY element count overflow".to_string())?;
    if total_elements > max_possible_lines {
        return Err(format!(
            "PLY element counts (vertices={vertex_count}, faces={face_count}) exceed payload size ({remaining_bytes} bytes)"
        ));
    }
    let max_indices = face_count
        .checked_mul(3)
        .ok_or_else(|| "PLY face index count overflow".to_string())?;

    let prop_idx = |names: &[&str]| props.iter().position(|p| names.iter().any(|n| p == n));
    let ix = prop_idx(&["x"]).ok_or("PLY missing vertex property x")?;
    let iy = prop_idx(&["y"]).ok_or("PLY missing vertex property y")?;
    let iz = prop_idx(&["z"]).ok_or("PLY missing vertex property z")?;
    let inx = prop_idx(&["nx"]);
    let iny = prop_idx(&["ny"]);
    let inz = prop_idx(&["nz"]);
    let iu = prop_idx(&["u", "s", "texture_u"]);
    let iv = prop_idx(&["v", "t", "texture_v"]);

    let mut positions = Vec::with_capacity(vertex_count);
    let mut normals = Vec::with_capacity(vertex_count);
    let mut uvs = Vec::with_capacity(vertex_count);
    let mut has_normals = true;
    for _ in 0..vertex_count {
        let Some(line) = lines.next() else { break };
        let vals: Vec<f32> = line
            .split_whitespace()
            .filter_map(|s| s.parse::<f32>().ok())
            .collect();
        if vals.len() <= ix.max(iy).max(iz) {
            continue;
        }
        positions.push([vals[ix], vals[iy], vals[iz]]);
        if let (Some(nx), Some(ny), Some(nz)) = (inx, iny, inz) {
            if vals.len() > nx.max(ny).max(nz) {
                normals.push(
                    Vec3::new(vals[nx], vals[ny], vals[nz])
                        .try_normalize()
                        .unwrap_or(Vec3::Y)
                        .to_array(),
                );
            } else {
                has_normals = false;
            }
        } else {
            has_normals = false;
        }
        if let (Some(u), Some(v)) = (iu, iv) {
            if vals.len() > u.max(v) {
                uvs.push([vals[u], vals[v]]);
            } else {
                uvs.push([0.0, 0.0]);
            }
        } else {
            uvs.push([0.0, 0.0]);
        }
    }

    let mut indices = Vec::with_capacity(max_indices);
    for _ in 0..face_count {
        let Some(line) = lines.next() else { break };
        let vals: Vec<u32> = line
            .split_whitespace()
            .filter_map(|s| s.parse::<u32>().ok())
            .collect();
        if vals.len() >= 4 {
            let n = (vals[0] as usize).min(vals.len() - 1);
            if n >= 3 {
                for k in 1..n - 1 {
                    let (a, b, c) = (vals[1], vals[1 + k], vals[2 + k]);
                    if (a as usize) < positions.len()
                        && (b as usize) < positions.len()
                        && (c as usize) < positions.len()
                    {
                        indices.extend_from_slice(&[a, b, c]);
                    }
                }
            }
        }
    }
    if indices.is_empty() {
        return Err(format!("no faces parsed from PLY {}", path.display()));
    }
    if !has_normals || normals.len() != positions.len() {
        normals = compute_smooth_normals(&positions, &indices);
    }
    let vertices = positions
        .into_iter()
        .zip(normals)
        .map(|(position, normal)| Vertex { position, normal })
        .collect();
    let mut images = vec![
        DecodedImage {
            width: 2,
            height: 2,
            rgba: [220, 218, 212, 255].repeat(4),
        },
        DecodedImage {
            width: 2,
            height: 2,
            rgba: [255, 130, 12, 255].repeat(4),
        },
    ];
    let mut parts = vec![ImportedPart {
        name: path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("ply_mesh")
            .to_string(),
        mesh: IndexedMesh {
            vertices,
            indices,
            emission: [0.0; 3],
        },
        texcoords: uvs,
        tangents: Vec::new(),
        base_color: Some(0),
        metallic_roughness: Some(1),
        emissive: None,
        normal: None,
        occlusion: None,
        normal_scale: 1.0,
        alpha_cutoff: 0.0,
        double_sided: false,
        alpha_blend: false,
        base_color_factor: [1.0; 3],
        metallic_factor: 0.0,
        roughness_factor: 0.85,
        skin_joints: Vec::new(),
        skin_weights: Vec::new(),
        bind_vertices: Vec::new(),
        node_name: None,
        mesh_name: None,
    }];
    let conversions_applied = apply_channel_conventions(&mut images, &parts, options);
    let mut part_refs: Vec<&mut ImportedPart> = parts.iter_mut().collect();
    normalize_or_scale_parts(&mut part_refs, options);
    let (bounds_min, bounds_max, total_vertices, total_triangles) = compute_scene_stats(&parts);
    Ok(ImportedScene {
        source_path: path.display().to_string(),
        format: "ply_ascii".into(),
        convention: options.convention,
        images,
        parts,
        bounds_min,
        bounds_max,
        total_vertices,
        total_triangles,
        conversions_applied,
        skeleton_joints: Vec::new(),
        animations: Vec::new(),
        morph_target_count: 0,
        morph_target_names: Vec::new(),
        morph_target_sets: Vec::new(),
    })
}

/// Generate a simplified LOD copy of an imported scene using `aether_render::simplify_mesh_lod` (`meshopt`).
pub fn generate_lod_for_scene(scene: &ImportedScene, target_ratio: f32) -> ImportedScene {
    let clamped_ratio = if target_ratio.is_finite() {
        target_ratio.clamp(0.05, 1.0)
    } else {
        1.0
    };
    let mut parts = Vec::with_capacity(scene.parts.len());
    let mut total_vertices = 0usize;
    let mut total_triangles = 0usize;
    for part in &scene.parts {
        let positions: Vec<[f32; 3]> = part.mesh.vertices.iter().map(|v| v.position).collect();
        let normals: Vec<[f32; 3]> = part.mesh.vertices.iter().map(|v| v.normal).collect();
        let dec = aether_render::simplify_mesh_lod(
            &positions,
            &normals,
            &part.texcoords,
            &part.mesh.indices,
            clamped_ratio,
        );
        let tangents = if part.tangents.is_empty() {
            Vec::new()
        } else {
            compute_tangents(&dec.positions, &dec.normals, &dec.uvs, &dec.indices)
        };
        let vertices: Vec<Vertex> = dec
            .positions
            .into_iter()
            .zip(dec.normals)
            .map(|(position, normal)| Vertex { position, normal })
            .collect();
        total_vertices += vertices.len();
        total_triangles += dec.indices.len() / 3;
        parts.push(ImportedPart {
            name: part.name.clone(),
            mesh: IndexedMesh {
                vertices,
                indices: dec.indices,
                emission: part.mesh.emission,
            },
            texcoords: dec.uvs,
            tangents,
            base_color: part.base_color,
            metallic_roughness: part.metallic_roughness,
            emissive: part.emissive,
            normal: part.normal,
            occlusion: part.occlusion,
            normal_scale: part.normal_scale,
            alpha_cutoff: part.alpha_cutoff,
            double_sided: part.double_sided,
            alpha_blend: part.alpha_blend,
            base_color_factor: part.base_color_factor,
            metallic_factor: part.metallic_factor,
            roughness_factor: part.roughness_factor,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            bind_vertices: Vec::new(),
            node_name: part.node_name.clone(),
            mesh_name: part.mesh_name.clone(),
        });
    }
    let mut conversions = scene.conversions_applied.clone();
    conversions.push(format!("lod_decimated_{:.2}", clamped_ratio));
    ImportedScene {
        source_path: scene.source_path.clone(),
        format: scene.format.clone(),
        convention: scene.convention,
        images: scene.images.clone(),
        parts,
        bounds_min: scene.bounds_min,
        bounds_max: scene.bounds_max,
        total_vertices,
        total_triangles,
        conversions_applied: conversions,
        skeleton_joints: scene.skeleton_joints.clone(),
        animations: scene.animations.clone(),
        morph_target_count: scene.morph_target_count,
        morph_target_names: scene.morph_target_names.clone(),
        // LOD decimation re-indexes vertices, invalidating vertex-indexed morph target deltas.
        morph_target_sets: Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Pure-Rust Level Importers: TrenchBroom .map, LDtk .ldtk, Tiled .tmj / .tmx
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct MapPlane {
    normal: Vec3,
    dist: f32,
    texture: String,
    u_axis: Option<(Vec3, f32)>,
    v_axis: Option<(Vec3, f32)>,
    scale: [f32; 2],
}

#[derive(Clone, Debug)]
struct MapEntity {
    props: BTreeMap<String, String>,
    brushes: Vec<Vec<MapPlane>>,
}

fn strip_map_line_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if b == b'\\' && in_quotes {
            escaped = true;
            i += 1;
            continue;
        }
        if b == b'"' {
            in_quotes = !in_quotes;
        } else if !in_quotes && b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return &line[..i];
        }
        i += 1;
    }
    line
}

fn parse_map_key_value(line: &str) -> Result<(String, String), String> {
    let trimmed = line.trim();
    let mut chars = trimmed.char_indices().peekable();
    let read_quoted = |chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>| -> Result<String, String> {
        while let Some(&(_, c)) = chars.peek() {
            if c.is_whitespace() {
                chars.next();
            } else {
                break;
            }
        }
        match chars.next() {
            Some((_, '"')) => {}
            _ => return Err(format!("expected quoted string in .map property line: '{trimmed}'")),
        }
        let mut out = String::new();
        let mut esc = false;
        for (_, c) in chars.by_ref() {
            if esc {
                out.push(c);
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                return Ok(out);
            } else {
                out.push(c);
            }
        }
        Err(format!("unclosed quote in .map property line: '{trimmed}'"))
    };
    let key = read_quoted(&mut chars)?;
    let val = read_quoted(&mut chars)?;
    for (_, rem) in chars {
        if !rem.is_whitespace() {
            return Err(format!("unexpected trailing token '{rem}' in .map property line: '{trimmed}'"));
        }
    }
    Ok((key, val))
}

fn parse_map_plane_line(line: &str) -> Result<MapPlane, String> {
    let mut rest = line.trim();
    let mut pts = [Vec3::ZERO; 3];
    for pt in &mut pts {
        rest = rest.trim_start();
        let Some(after_open) = rest.strip_prefix('(') else {
            return Err(format!("malformed TrenchBroom .map plane (missing '('): '{line}'"));
        };
        let Some(close_idx) = after_open.find(')') else {
            return Err(format!("malformed TrenchBroom .map plane (missing ')'): '{line}'"));
        };
        let inner = after_open[..close_idx].trim();
        let coords: Vec<&str> = inner.split_whitespace().collect();
        if coords.len() != 3 {
            return Err(format!(
                "malformed TrenchBroom .map plane point '({inner})' (expected 3 coordinates)"
            ));
        }
        let x: f32 = coords[0]
            .parse()
            .map_err(|_| format!("invalid plane coordinate '{}' in '{line}'", coords[0]))?;
        let y: f32 = coords[1]
            .parse()
            .map_err(|_| format!("invalid plane coordinate '{}' in '{line}'", coords[1]))?;
        let z: f32 = coords[2]
            .parse()
            .map_err(|_| format!("invalid plane coordinate '{}' in '{line}'", coords[2]))?;
        if !x.is_finite() || !y.is_finite() || !z.is_finite() {
            return Err(format!("non-finite plane coordinate in '{line}'"));
        }
        *pt = Vec3::new(x, y, z);
        rest = &after_open[close_idx + 1..];
    }

    rest = rest.trim_start();
    if rest.is_empty() {
        return Err(format!("malformed TrenchBroom .map plane (missing texture name): '{line}'"));
    }
    let (texture, after_tex) = if let Some(quoted) = rest.strip_prefix('"') {
        let Some(end_q) = quoted.find('"') else {
            return Err(format!("unclosed texture quote in .map plane: '{line}'"));
        };
        (quoted[..end_q].to_string(), quoted[end_q + 1..].trim_start())
    } else {
        let split_at = rest.find(char::is_whitespace).unwrap_or(rest.len());
        (rest[..split_at].to_string(), rest[split_at..].trim_start())
    };
    if texture.is_empty() {
        return Err(format!("empty texture name in .map plane: '{line}'"));
    }

    let mut u_axis = None;
    let mut v_axis = None;
    let mut scale = [1.0f32, 1.0f32];
    if after_tex.starts_with('[') {
        // Valve 220 UV axes: [ ux uy uz u_off ] [ vx vy vz v_off ] rot sx sy
        fn parse_bracket<'a>(s: &'a str, line: &str) -> Result<((Vec3, f32), &'a str), String> {
            let s = s.trim_start();
            let Some(inner_start) = s.strip_prefix('[') else {
                return Err(format!("malformed Valve 220 UV bracket in '{line}'"));
            };
            let Some(end_b) = inner_start.find(']') else {
                return Err(format!("unclosed Valve 220 UV bracket in '{line}'"));
            };
            let toks: Vec<&str> = inner_start[..end_b].split_whitespace().collect();
            if toks.len() != 4 {
                return Err(format!("expected 4 values in Valve 220 UV axis in '{line}'"));
            }
            let x: f32 = toks[0].parse().map_err(|_| format!("invalid UV axis float in '{line}'"))?;
            let y: f32 = toks[1].parse().map_err(|_| format!("invalid UV axis float in '{line}'"))?;
            let z: f32 = toks[2].parse().map_err(|_| format!("invalid UV axis float in '{line}'"))?;
            let off: f32 = toks[3].parse().map_err(|_| format!("invalid UV offset float in '{line}'"))?;
            if !x.is_finite() || !y.is_finite() || !z.is_finite() || !off.is_finite() {
                return Err(format!("non-finite UV axis value in '{line}'"));
            }
            Ok(((Vec3::new(x, y, z), off), &inner_start[end_b + 1..]))
        }
        let (ua, rem1) = parse_bracket(after_tex, line)?;
        let (va, rem2) = parse_bracket(rem1, line)?;
        u_axis = Some(ua);
        v_axis = Some(va);
        let tail: Vec<&str> = rem2.split_whitespace().collect();
        if tail.len() >= 3 {
            if let (Ok(sx), Ok(sy)) = (tail[1].parse::<f32>(), tail[2].parse::<f32>()) {
                if sx.is_finite() && sx.abs() > 1e-5 {
                    scale[0] = sx;
                }
                if sy.is_finite() && sy.abs() > 1e-5 {
                    scale[1] = sy;
                }
            }
        }
    } else if !after_tex.is_empty() {
        // Standard Quake: off_x off_y rot scale_x scale_y
        let tail: Vec<&str> = after_tex.split_whitespace().collect();
        if tail.len() < 5 {
            return Err(format!(
                "malformed standard .map plane texture parameters in '{line}'"
            ));
        }
        for tok in &tail[..5] {
            let v: f32 = tok
                .parse()
                .map_err(|_| format!("invalid plane texture parameter '{tok}' in '{line}'"))?;
            if !v.is_finite() {
                return Err(format!("non-finite plane texture parameter in '{line}'"));
            }
        }
        if let (Ok(sx), Ok(sy)) = (tail[3].parse::<f32>(), tail[4].parse::<f32>()) {
            if sx.abs() > 1e-5 {
                scale[0] = sx;
            }
            if sy.abs() > 1e-5 {
                scale[1] = sy;
            }
        }
    }

    // Quake/Valve .map plane winding: outward normal is (p2 - p0) x (p1 - p0)
    let normal = (pts[2] - pts[0])
        .cross(pts[1] - pts[0])
        .try_normalize()
        .ok_or_else(|| format!("degenerate collinear plane points in .map line: '{line}'"))?;
    let dist = normal.dot(pts[0]);
    Ok(MapPlane {
        normal,
        dist,
        texture,
        u_axis,
        v_axis,
        scale,
    })
}

fn parse_trenchbroom_map_text(text: &str) -> Result<Vec<MapEntity>, String> {
    let mut entities: Vec<MapEntity> = Vec::new();
    let mut depth: u32 = 0;
    let mut current_entity: Option<MapEntity> = None;
    let mut current_brush: Vec<MapPlane> = Vec::new();

    for (line_idx, raw_line) in text.lines().enumerate() {
        let clean = strip_map_line_comment(raw_line).trim();
        if clean.is_empty() {
            continue;
        }
        if clean == "{" {
            match depth {
                0 => {
                    depth = 1;
                    current_entity = Some(MapEntity {
                        props: BTreeMap::new(),
                        brushes: Vec::new(),
                    });
                }
                1 => {
                    depth = 2;
                    current_brush.clear();
                }
                _ => {
                    return Err(format!(
                        "unexpected nested '{{' inside brush at line {}",
                        line_idx + 1
                    ));
                }
            }
            continue;
        }
        if clean == "}" {
            match depth {
                2 => {
                    if current_brush.len() < 4 {
                        return Err(format!(
                            "TrenchBroom .map brush ending at line {} has only {} plane(s) (minimum 4)",
                            line_idx + 1,
                            current_brush.len()
                        ));
                    }
                    if let Some(ent) = current_entity.as_mut() {
                        ent.brushes.push(std::mem::take(&mut current_brush));
                    }
                    depth = 1;
                }
                1 => {
                    if let Some(ent) = current_entity.take() {
                        entities.push(ent);
                    }
                    depth = 0;
                }
                _ => {
                    return Err(format!("unexpected '}}' at line {}", line_idx + 1));
                }
            }
            continue;
        }

        match depth {
            1 => {
                let (k, v) = parse_map_key_value(clean)
                    .map_err(|e| format!("line {}: {e}", line_idx + 1))?;
                if let Some(ent) = current_entity.as_mut() {
                    ent.props.insert(k, v);
                }
            }
            2 => {
                let plane = parse_map_plane_line(clean)
                    .map_err(|e| format!("line {}: {e}", line_idx + 1))?;
                current_brush.push(plane);
            }
            _ => {
                return Err(format!(
                    "unexpected token outside entity block at line {}: '{clean}'",
                    line_idx + 1
                ));
            }
        }
    }

    if depth != 0 {
        return Err("unclosed '{' block in TrenchBroom .map file".to_string());
    }
    if entities.is_empty() {
        return Err("TrenchBroom .map contains no entities".to_string());
    }
    Ok(entities)
}

fn quake_to_aether(v: Vec3, scale_meters: f32) -> [f32; 3] {
    [v.x * scale_meters, v.z * scale_meters, -v.y * scale_meters]
}

fn quake_normal_to_aether(n: Vec3) -> [f32; 3] {
    Vec3::new(n.x, n.z, -n.y)
        .try_normalize()
        .unwrap_or(Vec3::Y)
        .to_array()
}

type BrushMeshResult = Result<(IndexedMesh, Vec<[f32; 2]>, Vec<[f32; 4]>), String>;

fn build_brush_mesh(planes: &[MapPlane], scale_meters: f32) -> BrushMeshResult {
    let n = planes.len();
    let mut face_verts: Vec<Vec<Vec3>> = vec![Vec::new(); n];
    const EPS_PLANE: f32 = 0.05;
    const EPS_DEDUP: f32 = 0.01;

    for i in 0..n {
        for j in (i + 1)..n {
            for k in (j + 1)..n {
                let mat = Mat3::from_cols(planes[i].normal, planes[j].normal, planes[k].normal)
                    .transpose();
                if mat.determinant().abs() <= 1e-6 {
                    continue;
                }
                let pt = mat.inverse() * Vec3::new(planes[i].dist, planes[j].dist, planes[k].dist);
                if !pt.is_finite() {
                    continue;
                }
                let inside = planes
                    .iter()
                    .all(|p| p.normal.dot(pt) - p.dist <= EPS_PLANE);
                if !inside {
                    continue;
                }
                for (m, plane) in planes.iter().enumerate() {
                    if (plane.normal.dot(pt) - plane.dist).abs() <= EPS_PLANE {
                        let list = &mut face_verts[m];
                        if !list.iter().any(|existing| existing.distance(pt) <= EPS_DEDUP) {
                            list.push(pt);
                        }
                    }
                }
            }
        }
    }

    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();

    for (face_idx, verts) in face_verts.iter().enumerate() {
        if verts.len() < 3 {
            continue;
        }
        let plane = &planes[face_idx];
        let centroid = verts.iter().copied().sum::<Vec3>() / (verts.len() as f32);
        let ref_u = (verts[0] - centroid)
            .try_normalize()
            .unwrap_or_else(|| {
                let axis = if plane.normal.x.abs() < 0.9 { Vec3::X } else { Vec3::Z };
                plane.normal.cross(axis).normalize()
            });
        let ref_v = plane.normal.cross(ref_u).normalize();

        let mut ordered = verts.clone();
        ordered.sort_by(|a, b| {
            let da = *a - centroid;
            let db = *b - centroid;
            let ang_a = da.dot(ref_v).atan2(da.dot(ref_u));
            let ang_b = db.dot(ref_v).atan2(db.dot(ref_u));
            ang_a.total_cmp(&ang_b)
        });

        let aether_n = quake_normal_to_aether(plane.normal);
        let base_idx = positions.len() as u32;
        for qv in &ordered {
            positions.push(quake_to_aether(*qv, scale_meters));
            normals.push(aether_n);
            let (u, v) = if let (Some((ua, uo)), Some((va, vo))) = (plane.u_axis, plane.v_axis) {
                (
                    (qv.dot(ua) / plane.scale[0] + uo) / 64.0,
                    (qv.dot(va) / plane.scale[1] + vo) / 64.0,
                )
            } else {
                (
                    qv.dot(ref_u) / (64.0 * plane.scale[0]),
                    qv.dot(ref_v) / (64.0 * plane.scale[1]),
                )
            };
            uvs.push([u, v]);
        }
        for k in 1..(ordered.len() - 1) {
            indices.extend_from_slice(&[base_idx, base_idx + k as u32, base_idx + k as u32 + 1]);
        }
    }

    if indices.is_empty() {
        return Err("TrenchBroom .map brush intersection produced zero faces".to_string());
    }
    let tangents = compute_tangents(&positions, &normals, &uvs, &indices);
    let vertices = positions
        .into_iter()
        .zip(normals)
        .map(|(position, normal)| Vertex { position, normal })
        .collect();
    Ok((
        IndexedMesh {
            vertices,
            indices,
            emission: [0.0; 3],
        },
        uvs,
        tangents,
    ))
}

fn append_box_mesh(
    positions: &mut Vec<[f32; 3]>,
    normals: &mut Vec<[f32; 3]>,
    uvs: &mut Vec<[f32; 2]>,
    indices: &mut Vec<u32>,
    min: Vec3,
    max: Vec3,
) {
    let faces: [([Vec3; 4], [f32; 3]); 6] = [
        // +Y top
        (
            [
                Vec3::new(min.x, max.y, max.z),
                Vec3::new(max.x, max.y, max.z),
                Vec3::new(max.x, max.y, min.z),
                Vec3::new(min.x, max.y, min.z),
            ],
            [0.0, 1.0, 0.0],
        ),
        // -Y bottom
        (
            [
                Vec3::new(min.x, min.y, min.z),
                Vec3::new(max.x, min.y, min.z),
                Vec3::new(max.x, min.y, max.z),
                Vec3::new(min.x, min.y, max.z),
            ],
            [0.0, -1.0, 0.0],
        ),
        // +Z front
        (
            [
                Vec3::new(min.x, min.y, max.z),
                Vec3::new(max.x, min.y, max.z),
                Vec3::new(max.x, max.y, max.z),
                Vec3::new(min.x, max.y, max.z),
            ],
            [0.0, 0.0, 1.0],
        ),
        // -Z back
        (
            [
                Vec3::new(max.x, min.y, min.z),
                Vec3::new(min.x, min.y, min.z),
                Vec3::new(min.x, max.y, min.z),
                Vec3::new(max.x, max.y, min.z),
            ],
            [0.0, 0.0, -1.0],
        ),
        // +X right
        (
            [
                Vec3::new(max.x, min.y, max.z),
                Vec3::new(max.x, min.y, min.z),
                Vec3::new(max.x, max.y, min.z),
                Vec3::new(max.x, max.y, max.z),
            ],
            [1.0, 0.0, 0.0],
        ),
        // -X left
        (
            [
                Vec3::new(min.x, min.y, min.z),
                Vec3::new(min.x, min.y, max.z),
                Vec3::new(min.x, max.y, max.z),
                Vec3::new(min.x, max.y, min.z),
            ],
            [-1.0, 0.0, 0.0],
        ),
    ];
    let quad_uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    for (corners, n) in faces {
        let base = positions.len() as u32;
        for (idx, c) in corners.iter().enumerate() {
            positions.push(c.to_array());
            normals.push(n);
            uvs.push(quad_uvs[idx]);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

fn make_box_part(name: String, center: Vec3, half_extents: Vec3, albedo_idx: usize, mr_idx: usize) -> ImportedPart {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    append_box_mesh(
        &mut positions,
        &mut normals,
        &mut uvs,
        &mut indices,
        center - half_extents,
        center + half_extents,
    );
    let tangents = compute_tangents(&positions, &normals, &uvs, &indices);
    let vertices = positions
        .into_iter()
        .zip(normals)
        .map(|(position, normal)| Vertex { position, normal })
        .collect();
    ImportedPart {
        name,
        mesh: IndexedMesh {
            vertices,
            indices,
            emission: [0.0; 3],
        },
        texcoords: uvs,
        tangents,
        base_color: Some(albedo_idx),
        metallic_roughness: Some(mr_idx),
        emissive: None,
        normal: None,
        occlusion: None,
        normal_scale: 1.0,
        alpha_cutoff: 0.0,
        double_sided: false,
        alpha_blend: false,
        base_color_factor: [1.0; 3],
        metallic_factor: 0.0,
        roughness_factor: 0.8,
        skin_joints: Vec::new(),
        skin_weights: Vec::new(),
        bind_vertices: Vec::new(),
        node_name: None,
        mesh_name: None,
    }
}

fn default_level_images() -> Vec<DecodedImage> {
    vec![
        // 0: neutral stone/greybox albedo
        DecodedImage {
            width: 2,
            height: 2,
            rgba: [188, 192, 198, 255].repeat(4),
        },
        // 1: roughness-metallic (R=255 AO, G=200 roughness, B=0 metallic)
        DecodedImage {
            width: 2,
            height: 2,
            rgba: [255, 200, 0, 255].repeat(4),
        },
        // 2: entity marker accent albedo
        DecodedImage {
            width: 2,
            height: 2,
            rgba: [64, 210, 145, 255].repeat(4),
        },
    ]
}

fn load_trenchbroom_map(path: &Path, options: &ImportOptions) -> Result<ImportedScene, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("read TrenchBroom .map {}: {e}", path.display()))?;
    let entities = parse_trenchbroom_map_text(&text)?;
    let scale_meters = 1.0f32 / 32.0;

    let mut images = default_level_images();
    let mut parts: Vec<ImportedPart> = Vec::new();
    let mut conversions = Vec::new();
    let mut brush_count = 0usize;
    let mut entity_count = 0usize;

    for (ent_idx, ent) in entities.iter().enumerate() {
        let classname = ent
            .props
            .get("classname")
            .map(String::as_str)
            .unwrap_or("entity");
        if ent.brushes.is_empty() {
            entity_count += 1;
            let origin_q = ent
                .props
                .get("origin")
                .map(|raw| {
                    let nums: Vec<f32> = raw
                        .split_whitespace()
                        .filter_map(|s| s.parse::<f32>().ok())
                        .collect();
                    if nums.len() >= 3 {
                        Vec3::new(nums[0], nums[1], nums[2])
                    } else {
                        Vec3::ZERO
                    }
                })
                .unwrap_or(Vec3::ZERO);
            let pos = Vec3::from_array(quake_to_aether(origin_q, scale_meters));
            parts.push(make_box_part(
                format!("entity_{classname}_{ent_idx}"),
                pos,
                Vec3::splat(0.25),
                2,
                1,
            ));
            conversions.push(format!(
                "map_entity:{classname}@{:.2},{:.2},{:.2}",
                pos.x, pos.y, pos.z
            ));
        } else {
            for (b_idx, brush) in ent.brushes.iter().enumerate() {
                brush_count += 1;
                let (mesh, uvs, tangents) = build_brush_mesh(brush, scale_meters)?;
                let tex_hint = brush
                    .first()
                    .map(|p| p.texture.as_str())
                    .unwrap_or("brush");
                parts.push(ImportedPart {
                    name: format!("{classname}_brush_{ent_idx}_{b_idx}_{tex_hint}"),
                    mesh,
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
                    alpha_blend: false,
                    base_color_factor: [1.0; 3],
                    metallic_factor: 0.0,
                    roughness_factor: 0.85,
                    skin_joints: Vec::new(),
                    skin_weights: Vec::new(),
                    bind_vertices: Vec::new(),
                    node_name: None,
                    mesh_name: None,
                });
            }
        }
    }

    if parts.is_empty() {
        return Err(format!("TrenchBroom .map '{}' produced no geometry or entities", path.display()));
    }

    let mut conv_notes = apply_channel_conventions(&mut images, &parts, options);
    conv_notes.push(format!(
        "trenchbroom_map:brushes={brush_count}:entities={entity_count}:scale=1_32"
    ));
    conv_notes.extend(conversions);
    let mut part_refs: Vec<&mut ImportedPart> = parts.iter_mut().collect();
    normalize_or_scale_parts(&mut part_refs, options);
    let (bounds_min, bounds_max, total_vertices, total_triangles) = compute_scene_stats(&parts);

    Ok(ImportedScene {
        source_path: path.display().to_string(),
        format: "trenchbroom_map".into(),
        convention: options.convention,
        images,
        parts,
        bounds_min,
        bounds_max,
        total_vertices,
        total_triangles,
        conversions_applied: conv_notes,
        skeleton_joints: Vec::new(),
        animations: Vec::new(),
        morph_target_count: 0,
        morph_target_names: Vec::new(),
        morph_target_sets: Vec::new(),
    })
}

fn load_ldtk_json(path: &Path, options: &ImportOptions) -> Result<ImportedScene, String> {
    let raw = fs::read(path).map_err(|e| format!("read LDtk {}: {e}", path.display()))?;
    let doc: Value = serde_json::from_slice(&raw)
        .map_err(|e| format!("invalid LDtk JSON {}: {e}", path.display()))?;
    let Some(root) = doc.as_object() else {
        return Err(format!("LDtk root must be a JSON object: {}", path.display()));
    };
    if !root.get("defs").is_some_and(Value::is_object) {
        return Err(format!("LDtk schema missing required 'defs' object: {}", path.display()));
    }
    let levels = root
        .get("levels")
        .and_then(Value::as_array)
        .filter(|arr| !arr.is_empty())
        .ok_or_else(|| format!("LDtk schema missing non-empty 'levels' array: {}", path.display()))?;

    let default_grid = root
        .get("defaultGridSize")
        .and_then(Value::as_f64)
        .unwrap_or(16.0)
        .max(1.0) as f32;

    let mut images = default_level_images();
    let mut parts: Vec<ImportedPart> = Vec::new();
    let mut entity_count = 0usize;
    let mut tile_blocks = 0usize;

    for (lvl_idx, level) in levels.iter().enumerate() {
        let lvl_name = level["identifier"]
            .as_str()
            .unwrap_or("Level")
            .to_string();
        let wx = level["worldX"].as_f64().unwrap_or(0.0) as f32 / default_grid;
        let wz = level["worldY"].as_f64().unwrap_or(0.0) as f32 / default_grid;

        if let Some(layers) = level.get("layerInstances").and_then(Value::as_array) {
            for (layer_idx, layer) in layers.iter().enumerate() {
                let l_id = layer["__identifier"].as_str().unwrap_or("Layer");
                let l_type = layer["__type"].as_str().unwrap_or("");
                let c_wid = layer["__cWid"].as_u64().unwrap_or(0) as usize;
                let grid_size = layer["__gridSize"]
                    .as_f64()
                    .unwrap_or(default_grid as f64)
                    .max(1.0) as f32;
                let cell_m = grid_size / default_grid;

                let mut positions = Vec::new();
                let mut normals = Vec::new();
                let mut uvs = Vec::new();
                let mut indices = Vec::new();

                if let Some(csv) = layer.get("intGridCsv").and_then(Value::as_array) {
                    if c_wid > 0 {
                        for (idx, val) in csv.iter().enumerate() {
                            if val.as_i64().unwrap_or(0) > 0 {
                                let gx = (idx % c_wid) as f32 * cell_m + wx;
                                let gz = (idx / c_wid) as f32 * cell_m + wz;
                                append_box_mesh(
                                    &mut positions,
                                    &mut normals,
                                    &mut uvs,
                                    &mut indices,
                                    Vec3::new(gx, 0.0, gz),
                                    Vec3::new(gx + cell_m, cell_m, gz + cell_m),
                                );
                                tile_blocks += 1;
                            }
                        }
                    }
                }

                for tiles_key in ["gridTiles", "autoLayerTiles"] {
                    if let Some(tiles) = layer.get(tiles_key).and_then(Value::as_array) {
                        for tile in tiles {
                            if let Some(px) = tile.get("px").and_then(Value::as_array) {
                                if px.len() >= 2 {
                                    let tx = (px[0].as_f64().unwrap_or(0.0) as f32 / grid_size) * cell_m + wx;
                                    let tz = (px[1].as_f64().unwrap_or(0.0) as f32 / grid_size) * cell_m + wz;
                                    append_box_mesh(
                                        &mut positions,
                                        &mut normals,
                                        &mut uvs,
                                        &mut indices,
                                        Vec3::new(tx, -0.1, tz),
                                        Vec3::new(tx + cell_m, 0.0, tz + cell_m),
                                    );
                                    tile_blocks += 1;
                                }
                            }
                        }
                    }
                }

                if !indices.is_empty() {
                    let tangents = compute_tangents(&positions, &normals, &uvs, &indices);
                    let vertices = positions
                        .into_iter()
                        .zip(normals)
                        .map(|(position, normal)| Vertex { position, normal })
                        .collect();
                    parts.push(ImportedPart {
                        name: format!("ldtk_{lvl_name}_{l_id}_{lvl_idx}_{layer_idx}"),
                        mesh: IndexedMesh {
                            vertices,
                            indices,
                            emission: [0.0; 3],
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
                        alpha_blend: false,
                        base_color_factor: [1.0; 3],
                        metallic_factor: 0.0,
                        roughness_factor: 0.85,
                        skin_joints: Vec::new(),
                        skin_weights: Vec::new(),
                        bind_vertices: Vec::new(),
                        node_name: None,
                        mesh_name: None,
                    });
                }

                if l_type == "Entities" || layer.get("entityInstances").is_some() {
                    if let Some(ents) = layer.get("entityInstances").and_then(Value::as_array) {
                        for (e_idx, ent) in ents.iter().enumerate() {
                            let e_id = ent["__identifier"].as_str().unwrap_or("Entity");
                            let (ex, ez) = match ent.get("px").and_then(Value::as_array) {
                                Some(px) if px.len() >= 2 => (
                                    (px[0].as_f64().unwrap_or(0.0) as f32 / grid_size) * cell_m + wx,
                                    (px[1].as_f64().unwrap_or(0.0) as f32 / grid_size) * cell_m + wz,
                                ),
                                _ => (wx, wz),
                            };
                            let ew = (ent["width"].as_f64().unwrap_or(grid_size as f64) as f32 / grid_size * 0.5 * cell_m).max(0.2);
                            let ed = (ent["height"].as_f64().unwrap_or(grid_size as f64) as f32 / grid_size * 0.5 * cell_m).max(0.2);
                            parts.push(make_box_part(
                                format!("ldtk_entity_{e_id}_{lvl_idx}_{e_idx}"),
                                Vec3::new(ex + ew, 0.5, ez + ed),
                                Vec3::new(ew, 0.5, ed),
                                2,
                                1,
                            ));
                            entity_count += 1;
                        }
                    }
                }
            }
        }

        if parts.is_empty() {
            let pw = (level["pxWid"].as_f64().unwrap_or(128.0) as f32 / default_grid).max(1.0);
            let ph = (level["pxHei"].as_f64().unwrap_or(128.0) as f32 / default_grid).max(1.0);
            parts.push(make_box_part(
                format!("ldtk_{lvl_name}_floor_{lvl_idx}"),
                Vec3::new(wx + pw * 0.5, -0.05, wz + ph * 0.5),
                Vec3::new(pw * 0.5, 0.05, ph * 0.5),
                0,
                1,
            ));
        }
    }

    let mut conv_notes = apply_channel_conventions(&mut images, &parts, options);
    conv_notes.push(format!(
        "ldtk:levels={}:blocks={tile_blocks}:entities={entity_count}",
        levels.len()
    ));
    let mut part_refs: Vec<&mut ImportedPart> = parts.iter_mut().collect();
    normalize_or_scale_parts(&mut part_refs, options);
    let (bounds_min, bounds_max, total_vertices, total_triangles) = compute_scene_stats(&parts);

    Ok(ImportedScene {
        source_path: path.display().to_string(),
        format: "ldtk_json".into(),
        convention: options.convention,
        images,
        parts,
        bounds_min,
        bounds_max,
        total_vertices,
        total_triangles,
        conversions_applied: conv_notes,
        skeleton_joints: Vec::new(),
        animations: Vec::new(),
        morph_target_count: 0,
        morph_target_names: Vec::new(),
        morph_target_sets: Vec::new(),
    })
}

fn decode_b64_bytes(input: &str) -> Result<Vec<u8>, String> {
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if !clean.len().is_multiple_of(4) {
        return Err("invalid base64 length in tile data".to_string());
    }
    let val = |c: u8| -> Result<u8, String> {
        match c {
            b'A'..=b'Z' => Ok(c - b'A'),
            b'a'..=b'z' => Ok(c - b'a' + 26),
            b'0'..=b'9' => Ok(c - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("invalid base64 byte '{}'", c as char)),
        }
    };
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.as_chunks::<4>().0 {
        let pad = usize::from(chunk[2] == b'=') + usize::from(chunk[3] == b'=');
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let c = if chunk[2] == b'=' { 0 } else { val(chunk[2])? };
        let d = if chunk[3] == b'=' { 0 } else { val(chunk[3])? };
        out.push((a << 2) | (b >> 4));
        if pad < 2 {
            out.push((b << 4) | (c >> 2));
        }
        if pad < 1 {
            out.push((c << 6) | d);
        }
    }
    Ok(out)
}

fn build_tiled_tilelayer_part(name: String, lw: usize, gids: &[u32], albedo_idx: usize, mr_idx: usize) -> Option<(ImportedPart, usize)> {
    if lw == 0 {
        return None;
    }
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut count = 0usize;
    for (idx, &raw_gid) in gids.iter().enumerate() {
        let gid = raw_gid & 0x1FFF_FFFF;
        if gid == 0 {
            continue;
        }
        let col = (idx % lw) as f32;
        let row = (idx / lw) as f32;
        append_box_mesh(
            &mut positions,
            &mut normals,
            &mut uvs,
            &mut indices,
            Vec3::new(col, 0.0, row),
            Vec3::new(col + 1.0, 1.0, row + 1.0),
        );
        count += 1;
    }
    if indices.is_empty() {
        return None;
    }
    let tangents = compute_tangents(&positions, &normals, &uvs, &indices);
    let vertices = positions
        .into_iter()
        .zip(normals)
        .map(|(position, normal)| Vertex { position, normal })
        .collect();
    Some((
        ImportedPart {
            name,
            mesh: IndexedMesh {
                vertices,
                indices,
                emission: [0.0; 3],
            },
            texcoords: uvs,
            tangents,
            base_color: Some(albedo_idx),
            metallic_roughness: Some(mr_idx),
            emissive: None,
            normal: None,
            occlusion: None,
            normal_scale: 1.0,
            alpha_cutoff: 0.0,
            double_sided: false,
            alpha_blend: false,
            base_color_factor: [1.0; 3],
            metallic_factor: 0.0,
            roughness_factor: 0.85,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            bind_vertices: Vec::new(),
            node_name: None,
            mesh_name: None,
        },
        count,
    ))
}

fn load_tiled_tmj(path: &Path, options: &ImportOptions) -> Result<ImportedScene, String> {
    let raw = fs::read(path).map_err(|e| format!("read Tiled .tmj {}: {e}", path.display()))?;
    let doc: Value = serde_json::from_slice(&raw)
        .map_err(|e| format!("invalid Tiled .tmj JSON {}: {e}", path.display()))?;
    let Some(root) = doc.as_object() else {
        return Err(format!("Tiled .tmj root must be a JSON object: {}", path.display()));
    };
    let map_w = root.get("width").and_then(Value::as_u64).unwrap_or(0) as usize;
    let map_h = root.get("height").and_then(Value::as_u64).unwrap_or(0) as usize;
    let tile_w = root.get("tilewidth").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let tile_h = root.get("tileheight").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    if map_w == 0 || map_h == 0 || !tile_w.is_finite() || tile_w <= 0.0 || !tile_h.is_finite() || tile_h <= 0.0 {
        return Err(format!(
            "Tiled .tmj missing valid positive width/height/tilewidth/tileheight: {}",
            path.display()
        ));
    }
    let layers = root
        .get("layers")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| format!("Tiled .tmj missing non-empty 'layers' array: {}", path.display()))?;

    let mut images = default_level_images();
    let mut parts: Vec<ImportedPart> = Vec::new();
    let mut tile_blocks = 0usize;
    let mut obj_count = 0usize;

    for (l_idx, layer) in layers.iter().enumerate() {
        let l_type = layer["type"].as_str().unwrap_or("");
        let l_name = layer["name"].as_str().unwrap_or("Layer");
        match l_type {
            "tilelayer" => {
                let lw = layer["width"].as_u64().unwrap_or(map_w as u64) as usize;
                let gids: Vec<u32> = if let Some(arr) = layer.get("data").and_then(Value::as_array) {
                    arr.iter().map(|v| v.as_u64().unwrap_or(0) as u32).collect()
                } else if let Some(b64) = layer.get("data").and_then(Value::as_str) {
                    if layer.get("compression").and_then(Value::as_str).is_some_and(|c| !c.is_empty()) {
                        return Err("compressed Tiled base64 layer data is unsupported; use CSV/JSON array or uncompressed base64".into());
                    }
                    let bytes = decode_b64_bytes(b64)?;
                    if !bytes.len().is_multiple_of(4) {
                        return Err(format!(
                            "Tiled .tmj '{}' base64 layer '{l_name}' has {} byte(s), expected multiple of 4",
                            path.display(),
                            bytes.len()
                        ));
                    }
                    bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|c| u32::from_le_bytes(*c))
                        .collect()
                } else {
                    Vec::new()
                };
                if let Some((part, cnt)) = build_tiled_tilelayer_part(
                    format!("tiled_{l_name}_{l_idx}"),
                    lw,
                    &gids,
                    0,
                    1,
                ) {
                    parts.push(part);
                    tile_blocks += cnt;
                }
            }
            "objectgroup" => {
                if let Some(objs) = layer.get("objects").and_then(Value::as_array) {
                    for (o_idx, obj) in objs.iter().enumerate() {
                        let o_name = obj["name"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .or_else(|| obj["type"].as_str().filter(|s| !s.is_empty()))
                            .unwrap_or("Object");
                        let ox = obj["x"].as_f64().unwrap_or(0.0) as f32 / tile_w;
                        let oz = obj["y"].as_f64().unwrap_or(0.0) as f32 / tile_h;
                        let ow = (obj["width"].as_f64().unwrap_or(tile_w as f64) as f32 / tile_w * 0.5).max(0.2);
                        let od = (obj["height"].as_f64().unwrap_or(tile_h as f64) as f32 / tile_h * 0.5).max(0.2);
                        parts.push(make_box_part(
                            format!("tiled_obj_{o_name}_{l_idx}_{o_idx}"),
                            Vec3::new(ox + ow, 0.5, oz + od),
                            Vec3::new(ow, 0.5, od),
                            2,
                            1,
                        ));
                        obj_count += 1;
                    }
                }
            }
            _ => {}
        }
    }

    if parts.is_empty() {
        parts.push(make_box_part(
            "tiled_bounds_floor".to_string(),
            Vec3::new(map_w as f32 * 0.5, -0.05, map_h as f32 * 0.5),
            Vec3::new(map_w as f32 * 0.5, 0.05, map_h as f32 * 0.5),
            0,
            1,
        ));
    }

    let mut conv_notes = apply_channel_conventions(&mut images, &parts, options);
    conv_notes.push(format!(
        "tiled_tmj:{}x{}:blocks={tile_blocks}:objects={obj_count}",
        map_w, map_h
    ));
    let mut part_refs: Vec<&mut ImportedPart> = parts.iter_mut().collect();
    normalize_or_scale_parts(&mut part_refs, options);
    let (bounds_min, bounds_max, total_vertices, total_triangles) = compute_scene_stats(&parts);

    Ok(ImportedScene {
        source_path: path.display().to_string(),
        format: "tiled_tmj".into(),
        convention: options.convention,
        images,
        parts,
        bounds_min,
        bounds_max,
        total_vertices,
        total_triangles,
        conversions_applied: conv_notes,
        skeleton_joints: Vec::new(),
        animations: Vec::new(),
        morph_target_count: 0,
        morph_target_names: Vec::new(),
        morph_target_sets: Vec::new(),
    })
}

fn load_tiled_tmx(path: &Path, options: &ImportOptions) -> Result<ImportedScene, String> {
    use xml::reader::{EventReader, XmlEvent};

    let raw = fs::read(path).map_err(|e| format!("read Tiled .tmx {}: {e}", path.display()))?;
    let parser = EventReader::new(Cursor::new(&raw));

    let mut map_w = 0usize;
    let mut map_h = 0usize;
    let mut tile_w = 0.0f32;
    let mut tile_h = 0.0f32;
    let mut saw_map = false;
    let mut layer_count = 0usize;

    let mut cur_layer_name = String::new();
    let mut cur_layer_w = 0usize;
    let mut in_data = false;
    let mut data_encoding = String::new();
    let mut data_compression = String::new();
    let mut data_text = String::new();
    let mut data_gids: Vec<u32> = Vec::new();
    let mut in_objectgroup = false;

    let mut images = default_level_images();
    let mut parts: Vec<ImportedPart> = Vec::new();
    let mut tile_blocks = 0usize;
    let mut obj_count = 0usize;

    for ev in parser {
        let event = ev.map_err(|e| format!("invalid Tiled .tmx XML {}: {e}", path.display()))?;
        match event {
            XmlEvent::StartElement { name, attributes, .. } => {
                let attr = |key: &str| -> Option<String> {
                    attributes
                        .iter()
                        .find(|a| a.name.local_name == key)
                        .map(|a| a.value.clone())
                };
                match name.local_name.as_str() {
                    "map" => {
                        saw_map = true;
                        map_w = attr("width").and_then(|v| v.parse().ok()).unwrap_or(0);
                        map_h = attr("height").and_then(|v| v.parse().ok()).unwrap_or(0);
                        tile_w = attr("tilewidth").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                        tile_h = attr("tileheight").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                        if map_w == 0
                            || map_h == 0
                            || !tile_w.is_finite()
                            || tile_w <= 0.0
                            || !tile_h.is_finite()
                            || tile_h <= 0.0
                        {
                            return Err(format!(
                                "Tiled .tmx <map> missing valid positive width/height/tilewidth/tileheight: {}",
                                path.display()
                            ));
                        }
                    }
                    "layer" => {
                        layer_count += 1;
                        cur_layer_name = attr("name").unwrap_or_else(|| format!("Layer_{layer_count}"));
                        cur_layer_w = attr("width").and_then(|v| v.parse().ok()).unwrap_or(map_w);
                    }
                    "data" => {
                        in_data = true;
                        data_encoding = attr("encoding").unwrap_or_default().to_ascii_lowercase();
                        data_compression = attr("compression").unwrap_or_default().to_ascii_lowercase();
                        data_text.clear();
                        data_gids.clear();
                    }
                    "tile" if in_data => {
                        let gid = attr("gid").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
                        data_gids.push(gid);
                    }
                    "objectgroup" => {
                        layer_count += 1;
                        in_objectgroup = true;
                    }
                    "object" if in_objectgroup => {
                        let tw = if tile_w > 0.0 { tile_w } else { 16.0 };
                        let th = if tile_h > 0.0 { tile_h } else { 16.0 };
                        let o_name = attr("name")
                            .filter(|s| !s.is_empty())
                            .or_else(|| attr("type").filter(|s| !s.is_empty()))
                            .unwrap_or_else(|| "Object".to_string());
                        let ox = attr("x").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / tw;
                        let oz = attr("y").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / th;
                        let ow = (attr("width").and_then(|v| v.parse::<f32>().ok()).unwrap_or(tw) / tw * 0.5).max(0.2);
                        let od = (attr("height").and_then(|v| v.parse::<f32>().ok()).unwrap_or(th) / th * 0.5).max(0.2);
                        parts.push(make_box_part(
                            format!("tmx_obj_{o_name}_{obj_count}"),
                            Vec3::new(ox + ow, 0.5, oz + od),
                            Vec3::new(ow, 0.5, od),
                            2,
                            1,
                        ));
                        obj_count += 1;
                    }
                    _ => {}
                }
            }
            XmlEvent::Characters(chars) | XmlEvent::CData(chars) if in_data => {
                data_text.push_str(&chars);
            }
            XmlEvent::EndElement { name } => match name.local_name.as_str() {
                "data" if in_data => {
                    in_data = false;
                    if data_encoding == "csv" {
                        data_gids.clear();
                        for raw_tok in data_text.split(',') {
                            let tok = raw_tok.trim();
                            if tok.is_empty() {
                                continue;
                            }
                            let gid = tok.parse::<u32>().map_err(|e| {
                                format!(
                                    "Tiled .tmx '{}' has invalid non-integer CSV tile gid '{tok}': {e}",
                                    path.display()
                                )
                            })?;
                            data_gids.push(gid);
                        }
                    } else if data_encoding == "base64" {
                        if !data_compression.is_empty() {
                            return Err("compressed Tiled .tmx base64 data is unsupported; use CSV or uncompressed base64".into());
                        }
                        let bytes = decode_b64_bytes(&data_text)?;
                        if !bytes.len().is_multiple_of(4) {
                            return Err(format!(
                                "Tiled .tmx '{}' base64 layer '{cur_layer_name}' has {} byte(s), expected multiple of 4",
                                path.display(),
                                bytes.len()
                            ));
                        }
                        data_gids = bytes
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|c| u32::from_le_bytes(*c))
                            .collect();
                    }
                    if let Some((part, cnt)) = build_tiled_tilelayer_part(
                        format!("tmx_{cur_layer_name}_{layer_count}"),
                        cur_layer_w,
                        &data_gids,
                        0,
                        1,
                    ) {
                        parts.push(part);
                        tile_blocks += cnt;
                    }
                }
                "objectgroup" => {
                    in_objectgroup = false;
                }
                _ => {}
            },
            _ => {}
        }
    }

    if !saw_map || layer_count == 0 {
        return Err(format!(
            "Tiled .tmx '{}' missing <map> or layers",
            path.display()
        ));
    }
    if parts.is_empty() {
        parts.push(make_box_part(
            "tmx_bounds_floor".to_string(),
            Vec3::new(map_w as f32 * 0.5, -0.05, map_h as f32 * 0.5),
            Vec3::new(map_w as f32 * 0.5, 0.05, map_h as f32 * 0.5),
            0,
            1,
        ));
    }

    let mut conv_notes = apply_channel_conventions(&mut images, &parts, options);
    conv_notes.push(format!(
        "tiled_tmx:{}x{}:blocks={tile_blocks}:objects={obj_count}",
        map_w, map_h
    ));
    let mut part_refs: Vec<&mut ImportedPart> = parts.iter_mut().collect();
    normalize_or_scale_parts(&mut part_refs, options);
    let (bounds_min, bounds_max, total_vertices, total_triangles) = compute_scene_stats(&parts);

    Ok(ImportedScene {
        source_path: path.display().to_string(),
        format: "tiled_tmx".into(),
        convention: options.convention,
        images,
        parts,
        bounds_min,
        bounds_max,
        total_vertices,
        total_triangles,
        conversions_applied: conv_notes,
        skeleton_joints: Vec::new(),
        animations: Vec::new(),
        morph_target_count: 0,
        morph_target_names: Vec::new(),
        morph_target_sets: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_drm_formats_with_legal_export_guidance() {
        for bad in ["pack.unitypackage", "Level.umap", "Hero.uasset", "Game.pak"] {
            let err = import_asset(Path::new(bad), &ImportOptions::default()).unwrap_err();
            assert!(err.contains("DRM") || err.contains("drm") || err.contains("refused"), "{err}");
        }
    }

    #[test]
    fn unity_metallic_smoothness_and_unreal_normal_flip_match_spec() {
        let mut unity_mr = vec![200u8, 0, 0, 55, 255, 10, 10, 255];
        convert_unity_metallic_smoothness(&mut unity_mr);
        // R=255 (AO), G=255-55=200 (roughness), B=200 (metallic)
        assert_eq!(&unity_mr[..4], &[255, 200, 200, 255]);
        assert_eq!(&unity_mr[4..8], &[255, 0, 255, 255]);

        let mut dx_norm = vec![128u8, 64, 255, 255];
        flip_normal_green(&mut dx_norm);
        assert_eq!(dx_norm, vec![128, 191, 255, 255]);
    }

    #[test]
    fn decodes_tga_and_bmp_roundtrip() {
        // Minimal 2x1 uncompressed 24-bit top-origin TGA (BGR: red, blue)
        let mut tga = vec![0u8; 18];
        tga[2] = 2;
        tga[12..14].copy_from_slice(&2u16.to_le_bytes());
        tga[14..16].copy_from_slice(&1u16.to_le_bytes());
        tga[16] = 24;
        tga[17] = 0x20; // top origin
        tga.extend_from_slice(&[0, 0, 255, 255, 0, 0]);
        let decoded = decode_tga_bytes(&tga).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert_eq!(decoded.rgba, vec![255, 0, 0, 255, 0, 0, 255, 255]);

        // Minimal 2x1 24-bit top-down BMP
        let mut bmp = vec![0u8; 54];
        bmp[0..2].copy_from_slice(b"BM");
        bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
        bmp[18..22].copy_from_slice(&2i32.to_le_bytes());
        bmp[22..26].copy_from_slice(&(-1i32).to_le_bytes());
        bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
        // Row stride = ceil(2*24/32)*4 = 8 bytes (6 pixel bytes + 2 padding)
        bmp.extend_from_slice(&[0, 255, 0, 255, 255, 0, 0, 0]);
        let decoded_bmp = decode_bmp_bytes(&bmp).unwrap();
        assert_eq!((decoded_bmp.width, decoded_bmp.height), (2, 1));
        assert_eq!(decoded_bmp.rgba, vec![0, 255, 0, 255, 0, 255, 255, 255]);
    }

    #[test]
    fn imports_lantern_glb_and_obj_with_auto_tangents() {
        let lantern = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/scenes/photoreal-studio/Lantern.glb");
        let scene = import_asset(&lantern, &ImportOptions::default()).unwrap();
        assert_eq!(scene.parts.len(), 3);
        assert_eq!(scene.total_vertices, 4145);
        assert_eq!(scene.total_triangles, 16182 / 3);
        assert_eq!(scene.images.len(), 4);

        let obj_dir = std::env::temp_dir().join(format!("aether_obj_test_{}", std::process::id()));
        fs::create_dir_all(&obj_dir).unwrap();
        fs::write(
            obj_dir.join("crate.mtl"),
            "newmtl Wood\nKd 0.8 0.4 0.2\nPr 0.5\n",
        )
        .unwrap();
        fs::write(
            obj_dir.join("crate.obj"),
            "mtllib crate.mtl\nusemtl Wood\nv -1 0 -1\nv 1 0 -1\nv 1 0 1\nv -1 0 1\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3 4/4\n",
        )
        .unwrap();
        let obj_scene = import_asset(
            &obj_dir.join("crate.obj"),
            &ImportOptions {
                convention: ChannelConvention::Unreal,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(obj_scene.total_triangles, 2);
        let _ = fs::remove_dir_all(&obj_dir);
    }

    #[test]
    fn imports_ascii_fbx_binary_and_ascii_stl_and_ply() {
        let dir = std::env::temp_dir().join(format!("aether_formats_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();

        let fbx_path = dir.join("quad.fbx");
        fs::write(
            &fbx_path,
            r#"; FBX 7.4.0 project file
Objects: {
    Geometry: 100, "Geometry::Quad", "Mesh" {
        Vertices: *12 { a: -1,0,-1, 1,0,-1, 1,0,1, -1,0,1 }
        PolygonVertexIndex: *4 { a: 0, 1, 2, -4 }
    }
    Material: 200, "Material::Gold", "" {
        P: "DiffuseColor", "Color", "", "A", 0.9, 0.7, 0.2
    }
}
"#,
        )
        .unwrap();
        let fbx = import_asset(&fbx_path, &ImportOptions::default()).unwrap();
        assert_eq!(fbx.format, "fbx_ascii");
        assert_eq!(fbx.total_triangles, 2);

        let bstl_path = dir.join("tri_bin.stl");
        let mut bstl = vec![0u8; 84];
        bstl[80..84].copy_from_slice(&1u32.to_le_bytes());
        let mut push_v = |v: [f32; 3]| {
            for c in v {
                bstl.extend_from_slice(&c.to_le_bytes());
            }
        };
        push_v([0.0, 1.0, 0.0]);
        push_v([0.0, 0.0, 0.0]);
        push_v([1.0, 0.0, 0.0]);
        push_v([0.0, 0.0, 1.0]);
        bstl.extend_from_slice(&0u16.to_le_bytes());
        fs::write(&bstl_path, &bstl).unwrap();
        let bstl_scene = import_asset(&bstl_path, &ImportOptions::default()).unwrap();
        assert_eq!(bstl_scene.format, "stl_binary");
        assert_eq!(bstl_scene.total_triangles, 1);

        let astl_path = dir.join("tri_ascii.stl");
        fs::write(
            &astl_path,
            "solid tri\nfacet normal 0 1 0\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 0 1\nendloop\nendfacet\nendsolid tri\n",
        )
        .unwrap();
        let astl_scene = import_asset(&astl_path, &ImportOptions::default()).unwrap();
        assert_eq!(astl_scene.format, "stl_ascii");
        assert_eq!(astl_scene.total_triangles, 1);

        let ply_path = dir.join("quad.ply");
        fs::write(
            &ply_path,
            "ply\nformat ascii 1.0\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n-1 0 -1\n1 0 -1\n1 0 1\n-1 0 1\n4 0 1 2 3\n",
        )
        .unwrap();
        let ply_scene = import_asset(&ply_path, &ImportOptions::default()).unwrap();
        assert_eq!(ply_scene.format, "ply_ascii");
        assert_eq!(ply_scene.total_triangles, 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn generates_real_lod_for_bundled_lantern_glb() {
        let lantern = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/scenes/photoreal-studio/Lantern.glb");
        let scene = import_asset(&lantern, &ImportOptions::default()).expect("import Lantern.glb");
        let lod = generate_lod_for_scene(&scene, 0.4);
        assert!(
            lod.total_triangles < scene.total_triangles && lod.total_triangles > 100,
            "expected meaningful LOD reduction: {} -> {}",
            scene.total_triangles,
            lod.total_triangles
        );
    }

    #[test]
    fn extracts_gltf_skeleton_joints_ibms_and_morph_targets() {
        fn encode_b64(bytes: &[u8]) -> String {
            const TABLE: &[u8; 64] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
            let mut out = String::new();
            for chunk in bytes.chunks(3) {
                let b0 = chunk[0] as u32;
                let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
                let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
                let triple = (b0 << 16) | (b1 << 8) | b2;
                out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
                out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
                out.push(if chunk.len() > 1 {
                    TABLE[((triple >> 6) & 0x3F) as usize] as char
                } else {
                    '='
                });
                out.push(if chunk.len() > 2 {
                    TABLE[(triple & 0x3F) as usize] as char
                } else {
                    '='
                });
            }
            out
        }

        let mut bin = Vec::<u8>::new();
        let push_f32s = |dst: &mut Vec<u8>, vals: &[f32]| {
            for v in vals {
                dst.extend_from_slice(&v.to_le_bytes());
            }
        };
        // 0..36: base triangle positions (3 * vec3)
        push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        // 36..72: morph target 0 position deltas
        push_f32s(&mut bin, &[0.0, 0.1, 0.0, 0.0, 0.1, 0.0, 0.0, 0.2, 0.0]);
        // 72..108: morph target 1 position deltas
        push_f32s(&mut bin, &[0.0, 0.0, 0.1, 0.0, 0.0, 0.1, 0.0, 0.0, 0.2]);
        // 108..236: 2 inverse bind matrices (identity + translation by [0, -1.5, 0])
        let ibm0 = Mat4::IDENTITY.to_cols_array();
        let ibm1 = Mat4::from_translation(Vec3::new(0.0, -1.5, 0.0)).to_cols_array();
        push_f32s(&mut bin, &ibm0);
        push_f32s(&mut bin, &ibm1);
        // 236..260: JOINTS_0 (3 * VEC4 of u16)
        for j in [0u16, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0] {
            bin.extend_from_slice(&j.to_le_bytes());
        }
        // 260..308: WEIGHTS_0 (3 * VEC4 of f32)
        push_f32s(&mut bin, &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);

        let uri = format!("data:application/octet-stream;base64,{}", encode_b64(&bin));
        let gltf_json = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0, 1] }],
            "nodes": [
                { "name": "MeshNode", "mesh": 0, "skin": 0 },
                { "name": "Root", "translation": [0.0, 0.5, 0.0], "children": [2] },
                { "name": "Head", "translation": [0.0, 1.5, 0.0], "scale": [1.0, 1.0, 1.0] }
            ],
            "skins": [{
                "inverseBindMatrices": 3,
                "joints": [1, 2]
            }],
            "meshes": [{
                "name": "CharacterHead",
                "extras": { "targetNames": ["Smile", "Blink"] },
                "primitives": [{
                    "attributes": { "POSITION": 0, "JOINTS_0": 4, "WEIGHTS_0": 5 },
                    "targets": [
                        { "POSITION": 1 },
                        { "POSITION": 2 }
                    ]
                }]
            }],
            "buffers": [{ "uri": uri, "byteLength": bin.len() }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": 0, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 36, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 72, "byteLength": 36 },
                { "buffer": 0, "byteOffset": 108, "byteLength": 128 },
                { "buffer": 0, "byteOffset": 236, "byteLength": 24 },
                { "buffer": 0, "byteOffset": 260, "byteLength": 48 }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,0,0], "max": [1,1,0] },
                { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,0.1,0], "max": [0,0.2,0] },
                { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,0,0.1], "max": [0,0,0.2] },
                { "bufferView": 3, "componentType": 5126, "count": 2, "type": "MAT4" },
                { "bufferView": 4, "componentType": 5123, "count": 3, "type": "VEC4" },
                { "bufferView": 5, "componentType": 5126, "count": 3, "type": "VEC4" }
            ]
        });

        let dir = std::env::temp_dir().join(format!("aether_skin_morph_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rigged_face.gltf");
        fs::write(&path, serde_json::to_vec(&gltf_json).unwrap()).unwrap();

        let scene = import_asset(&path, &ImportOptions::default()).expect("import rigged_face.gltf");
        assert_eq!(scene.skeleton_joints.len(), 2);
        assert_eq!(scene.skeleton_joints[0].name, "Root");
        assert_eq!(scene.skeleton_joints[0].parent, None);
        assert_eq!(scene.skeleton_joints[0].translation, [0.0, 0.5, 0.0]);
        assert_eq!(scene.skeleton_joints[1].name, "Head");
        assert_eq!(scene.skeleton_joints[1].parent, Some(0));
        assert_eq!(scene.skeleton_joints[1].translation, [0.0, 1.5, 0.0]);
        assert_eq!(
            scene.skeleton_joints[1].inverse_bind_matrix,
            Mat4::from_translation(Vec3::new(0.0, -1.5, 0.0)).to_cols_array_2d()
        );
        assert_eq!(scene.morph_target_count, 2);
        assert_eq!(scene.morph_target_names, vec!["Smile".to_string(), "Blink".to_string()]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn lantern_glb_lods_are_strictly_monotonic_across_075_050_025() {
        let lantern = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/scenes/photoreal-studio/Lantern.glb");
        let scene = import_asset(&lantern, &ImportOptions::default()).expect("import Lantern.glb");
        let base = scene.total_triangles;
        let lod75 = generate_lod_for_scene(&scene, 0.75).total_triangles;
        let lod50 = generate_lod_for_scene(&scene, 0.50).total_triangles;
        let lod25 = generate_lod_for_scene(&scene, 0.25).total_triangles;
        assert!(
            base >= lod75 && lod75 >= lod50 && lod50 >= lod25 && lod25 < base && lod25 > 0,
            "non-monotonic Lantern.glb LODs: [{base}, {lod75}, {lod50}, {lod25}]"
        );
    }

    #[test]
    fn decodes_ktx2_uncompressed_and_rejects_truncated_webp_exr_ktx2() {
        // Minimal valid 2x2 uncompressed R8G8B8A8_UNORM KTX2
        let w = 2u32;
        let h = 2u32;
        let pixels: Vec<u8> = [200u8, 120, 60, 255].repeat((w * h) as usize);
        let mut dfd_samples = Vec::new();
        for (ch_idx, bit_off) in [0u16, 8, 16, 24].into_iter().enumerate() {
            dfd_samples.extend_from_slice(&bit_off.to_le_bytes());
            dfd_samples.push(7);
            dfd_samples.push(ch_idx as u8);
            dfd_samples.extend_from_slice(&0u32.to_le_bytes());
            dfd_samples.extend_from_slice(&0u32.to_le_bytes());
            dfd_samples.extend_from_slice(&0u32.to_le_bytes());
            dfd_samples.extend_from_slice(&255u32.to_le_bytes());
        }
        let dfd_total = (4 + 24 + dfd_samples.len()) as u32;
        let mut dfd = Vec::new();
        dfd.extend_from_slice(&dfd_total.to_le_bytes());
        dfd.extend_from_slice(&0u16.to_le_bytes());
        dfd.extend_from_slice(&2u16.to_le_bytes());
        dfd.extend_from_slice(&[1, 0, 2, 1, 1, 1, 1, 4]);
        dfd.extend_from_slice(&dfd_samples);

        let dfd_off = 104u32;
        let data_off = dfd_off + dfd.len() as u32;
        let mut ktx2_bytes = Vec::new();
        ktx2_bytes.extend_from_slice(b"\xABKTX 20\xBB\r\n\x1A\n");
        for v in [37u32, 1, w, h, 0, 0, 1, 1, 0] {
            ktx2_bytes.extend_from_slice(&v.to_le_bytes());
        }
        for v in [dfd_off, dfd.len() as u32, 0, 0] {
            ktx2_bytes.extend_from_slice(&v.to_le_bytes());
        }
        ktx2_bytes.extend_from_slice(&0u64.to_le_bytes());
        ktx2_bytes.extend_from_slice(&0u64.to_le_bytes());
        ktx2_bytes.extend_from_slice(&(data_off as u64).to_le_bytes());
        ktx2_bytes.extend_from_slice(&(pixels.len() as u64).to_le_bytes());
        ktx2_bytes.extend_from_slice(&(pixels.len() as u64).to_le_bytes());
        ktx2_bytes.extend_from_slice(&dfd);
        ktx2_bytes.extend_from_slice(&pixels);

        let decoded = decode_image_bytes(&ktx2_bytes, Some("image/ktx2")).expect("decode KTX2");
        assert_eq!((decoded.width, decoded.height), (2, 2));
        assert_eq!(decoded.rgba, pixels);

        let err_ktx = decode_image_bytes(b"\xABKTX 20\xBB\r\n\x1A\n\x00\x00", Some("image/ktx2"))
            .unwrap_err()
            .to_ascii_lowercase();
        assert!(err_ktx.contains("ktx2"), "{err_ktx}");

        let err_webp = decode_image_bytes(b"RIFF\x10\x00\x00\x00WEBPVP8L", Some("image/webp"))
            .unwrap_err()
            .to_ascii_lowercase();
        assert!(err_webp.contains("webp"), "{err_webp}");

        let err_exr = decode_image_bytes(b"\x76\x2F\x31\x01\x02\x00\x00\x00", Some("image/x-exr"))
            .unwrap_err()
            .to_ascii_lowercase();
        assert!(err_exr.contains("exr"), "{err_exr}");
    }

    #[test]
    fn validate_gltf_asset_rejects_empty_and_out_of_bounds_gltf() {
        assert!(validate_gltf_asset(Path::new("zero.glb"), b"").is_err());
        let bad_json = serde_json::to_vec(&json!({
            "asset": { "version": "2.0" },
            "scene": 99,
            "scenes": [{ "nodes": [42] }],
            "nodes": [{ "mesh": 77 }],
            "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
            "buffers": [{ "byteLength": 16 }],
            "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 16 }],
            "accessors": [{ "bufferView": 9, "componentType": 5126, "count": 3, "type": "VEC3" }]
        }))
        .unwrap();
        let err = validate_gltf_asset(Path::new("bad.gltf"), &bad_json).unwrap_err();
        assert!(
            err.to_ascii_lowercase().contains("out of bounds")
                || err.to_ascii_lowercase().contains("invalid"),
            "{err}"
        );
    }

    #[test]
    fn validate_gltf_and_import_reject_oob_position_accessor_without_panic() {
        let oob_doc = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "mesh": 0 }],
            "meshes": [{ "primitives": [{ "attributes": { "POSITION": 99 } }] }],
            "buffers": [{ "byteLength": 12 }],
            "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 12 }],
            "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 1, "type": "VEC3" }]
        });
        let gltf_bytes = serde_json::to_vec(&oob_doc).unwrap();
        let gltf_err = validate_gltf_asset(Path::new("oob.gltf"), &gltf_bytes).unwrap_err();
        assert!(
            gltf_err.contains("POSITION") && gltf_err.contains("99") && gltf_err.contains("out of bounds"),
            "{gltf_err}"
        );

        // Wrap identical OOB JSON in a GLB container and verify both validate_gltf_asset and import_asset return Err cleanly.
        let mut json_chunk = gltf_bytes.clone();
        while !json_chunk.len().is_multiple_of(4) {
            json_chunk.push(b' ');
        }
        let bin_chunk = vec![0u8; 12];
        let total_len = 12 + 8 + json_chunk.len() + 8 + bin_chunk.len();
        let mut glb_bytes = Vec::with_capacity(total_len);
        glb_bytes.extend_from_slice(b"glTF");
        glb_bytes.extend_from_slice(&2u32.to_le_bytes());
        glb_bytes.extend_from_slice(&(total_len as u32).to_le_bytes());
        glb_bytes.extend_from_slice(&(json_chunk.len() as u32).to_le_bytes());
        glb_bytes.extend_from_slice(b"JSON");
        glb_bytes.extend_from_slice(&json_chunk);
        glb_bytes.extend_from_slice(&(bin_chunk.len() as u32).to_le_bytes());
        glb_bytes.extend_from_slice(b"BIN\0");
        glb_bytes.extend_from_slice(&bin_chunk);

        let glb_err = validate_gltf_asset(Path::new("oob.glb"), &glb_bytes).unwrap_err();
        assert!(
            glb_err.contains("POSITION") && glb_err.contains("99") && glb_err.contains("out of bounds"),
            "{glb_err}"
        );

        let dir = std::env::temp_dir().join(format!("aether_oob_pos_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let gltf_path = dir.join("oob.gltf");
        let glb_path = dir.join("oob.glb");
        fs::write(&gltf_path, &gltf_bytes).unwrap();
        fs::write(&glb_path, &glb_bytes).unwrap();

        let imp_gltf_err = import_asset(&gltf_path, &ImportOptions::default()).unwrap_err();
        assert!(imp_gltf_err.contains("out of bounds"), "{imp_gltf_err}");
        let imp_glb_err = import_asset(&glb_path, &ImportOptions::default()).unwrap_err();
        assert!(imp_glb_err.contains("out of bounds"), "{imp_glb_err}");

        // Also verify out-of-bounds indices, targets, material, skin, children, textures, images, and animations.
        for bad_case in [
            json!({
                "asset": { "version": "2.0" },
                "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 5 }] }],
                "buffers": [{ "byteLength": 12 }],
                "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 12 }],
                "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 1, "type": "VEC3" }]
            }),
            json!({
                "asset": { "version": "2.0" },
                "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "targets": [{ "POSITION": 4 }] }] }],
                "buffers": [{ "byteLength": 12 }],
                "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 12 }],
                "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 1, "type": "VEC3" }]
            }),
            json!({
                "asset": { "version": "2.0" },
                "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "material": 2 }] }],
                "buffers": [{ "byteLength": 12 }],
                "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 12 }],
                "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 1, "type": "VEC3" }]
            }),
            json!({
                "asset": { "version": "2.0" },
                "nodes": [{ "mesh": 0, "skin": 1, "children": [3] }],
                "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
                "buffers": [{ "byteLength": 12 }],
                "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 12 }],
                "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 1, "type": "VEC3" }]
            }),
            json!({
                "asset": { "version": "2.0" },
                "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
                "textures": [{ "source": 2 }],
                "buffers": [{ "byteLength": 12 }],
                "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 12 }],
                "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 1, "type": "VEC3" }]
            }),
            json!({
                "asset": { "version": "2.0" },
                "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
                "animations": [{ "samplers": [{ "input": 3, "output": 0 }], "channels": [] }],
                "buffers": [{ "byteLength": 12 }],
                "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 12 }],
                "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 1, "type": "VEC3" }]
            }),
        ] {
            let bytes = serde_json::to_vec(&bad_case).unwrap();
            let err = validate_gltf_asset(Path::new("oob_case.gltf"), &bytes).unwrap_err();
            assert!(err.contains("out of bounds"), "{err}");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn imports_trenchbroom_map_ldtk_tmj_tmx_and_rejects_malformed() {
        let dir = std::env::temp_dir().join(format!("aether_level_import_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();

        // 1. Valid TrenchBroom Valve 220 .map
        let map_path = dir.join("arena.map");
        fs::write(
            &map_path,
            r#"// Game: Quake
// Format: Valve
{
"classname" "worldspawn"
"mapversion" "220"
{
( -128 -128 0 ) ( -128 128 0 ) ( 128 -128 0 ) __TB_empty [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1
( -128 -128 -16 ) ( 128 -128 -16 ) ( -128 128 -16 ) __TB_empty [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1
( -128 -128 -16 ) ( -128 128 -16 ) ( -128 -128 0 ) __TB_empty [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1
( 128 128 -16 ) ( 128 -128 -16 ) ( 128 128 0 ) __TB_empty [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1
( -128 128 -16 ) ( 128 128 -16 ) ( -128 128 0 ) __TB_empty [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1
( 128 -128 -16 ) ( -128 -128 -16 ) ( 128 -128 0 ) __TB_empty [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1
}
}
{
"classname" "info_player_start"
"origin" "0 0 32"
}
"#,
        )
        .unwrap();
        let map_scene = import_asset(&map_path, &ImportOptions::default()).expect("import valid .map");
        assert_eq!(map_scene.format, "trenchbroom_map");
        assert_eq!(map_scene.parts.len(), 2);
        assert!(map_scene.total_triangles >= 24);
        assert!((map_scene.bounds_min[0] - (-4.0)).abs() < 1e-3);
        assert!((map_scene.bounds_max[0] - 4.0).abs() < 1e-3);

        // Malformed .map rejected cleanly
        let bad_map = dir.join("bad.map");
        fs::write(&bad_map, "{\n\"classname\" \"worldspawn\"\n{\n( 0 0 0 ) ( 1 0 0 ) BROKEN_PLANE_SYNTAX\n").unwrap();
        assert!(import_asset(&bad_map, &ImportOptions::default()).is_err());

        // 2. Valid LDtk + invalid LDtk
        let ldtk_path = dir.join("world.ldtk");
        fs::write(
            &ldtk_path,
            serde_json::to_string(&json!({
                "jsonVersion": "1.5.3",
                "defaultGridSize": 16,
                "defs": { "layers": [], "entities": [] },
                "levels": [{
                    "identifier": "Level_0",
                    "worldX": 0,
                    "worldY": 0,
                    "pxWid": 64,
                    "pxHei": 64,
                    "layerInstances": [
                        {
                            "__identifier": "Walls",
                            "__type": "IntGrid",
                            "__cWid": 2,
                            "__cHei": 2,
                            "__gridSize": 16,
                            "intGridCsv": [1, 0, 1, 1]
                        },
                        {
                            "__identifier": "Entities",
                            "__type": "Entities",
                            "__gridSize": 16,
                            "entityInstances": [{ "__identifier": "PlayerSpawn", "px": [16, 16], "width": 16, "height": 16 }]
                        }
                    ]
                }]
            }))
            .unwrap(),
        )
        .unwrap();
        let ldtk_scene = import_asset(&ldtk_path, &ImportOptions::default()).expect("import valid .ldtk");
        assert_eq!(ldtk_scene.format, "ldtk_json");
        assert_eq!(ldtk_scene.parts.len(), 2);
        assert!(ldtk_scene.total_triangles >= 48);

        let bad_ldtk = dir.join("bad.ldtk");
        fs::write(&bad_ldtk, r#"{"jsonVersion":"1.5.3"}"#).unwrap();
        assert!(import_asset(&bad_ldtk, &ImportOptions::default()).is_err());

        // 3. Valid Tiled .tmj + corrupt .tmj
        let tmj_path = dir.join("map.tmj");
        fs::write(
            &tmj_path,
            serde_json::to_string(&json!({
                "width": 2,
                "height": 2,
                "tilewidth": 16,
                "tileheight": 16,
                "layers": [
                    { "type": "tilelayer", "name": "Ground", "width": 2, "height": 2, "data": [1, 0, 0, 2] },
                    { "type": "objectgroup", "name": "Spawns", "objects": [{ "name": "Start", "x": 16, "y": 16, "width": 16, "height": 16 }] }
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        let tmj_scene = import_asset(&tmj_path, &ImportOptions::default()).expect("import valid .tmj");
        assert_eq!(tmj_scene.format, "tiled_tmj");
        assert_eq!(tmj_scene.parts.len(), 2);

        let bad_tmj = dir.join("bad.tmj");
        fs::write(&bad_tmj, "{corrupt tiled json").unwrap();
        assert!(import_asset(&bad_tmj, &ImportOptions::default()).is_err());

        // 4. Valid Tiled .tmx + malformed .tmx
        let tmx_path = dir.join("map.tmx");
        fs::write(
            &tmx_path,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<map version="1.10" orientation="orthogonal" width="2" height="2" tilewidth="16" tileheight="16">
  <layer id="1" name="Ground" width="2" height="2">
    <data encoding="csv">1,0,2,1</data>
  </layer>
  <objectgroup id="2" name="Spawns">
    <object id="1" name="Hero" x="16" y="16" width="16" height="16"/>
  </objectgroup>
</map>"#,
        )
        .unwrap();
        let tmx_scene = import_asset(&tmx_path, &ImportOptions::default()).expect("import valid .tmx");
        assert_eq!(tmx_scene.format, "tiled_tmx");
        assert_eq!(tmx_scene.parts.len(), 2);

        let bad_tmx = dir.join("bad.tmx");
        fs::write(&bad_tmx, "<map width=\"0\" height=\"0\"></map>").unwrap();
        assert!(import_asset(&bad_tmx, &ImportOptions::default()).is_err());

        // Non-integer CSV token in .tmx must return Err (while whitespace/newlines are tolerated)
        let bad_csv_tmx = dir.join("bad_csv.tmx");
        fs::write(
            &bad_csv_tmx,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<map version="1.10" orientation="orthogonal" width="2" height="2" tilewidth="16" tileheight="16">
  <layer id="1" name="Ground" width="2" height="2">
    <data encoding="csv">1,not_an_int,2,1</data>
  </layer>
</map>"#,
        )
        .unwrap();
        assert!(import_asset(&bad_csv_tmx, &ImportOptions::default()).is_err());

        let trailing_nl_tmx = dir.join("trailing_nl.tmx");
        fs::write(
            &trailing_nl_tmx,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<map version="1.10" orientation="orthogonal" width="2" height="2" tilewidth="16" tileheight="16">
  <layer id="1" name="Ground" width="2" height="2">
    <data encoding="csv">
1,0,
2,1,
    </data>
  </layer>
</map>"#,
        )
        .unwrap();
        assert!(import_asset(&trailing_nl_tmx, &ImportOptions::default()).is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn imports_gltf_preserving_node_and_mesh_names_across_9_challenger_cases() {
        let mut bin = Vec::<u8>::new();
        for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        // Pad BIN chunk to 4 bytes (36 is already a multiple of 4).
        let cases: Vec<(Option<&str>, Option<&str>, Option<&str>)> = vec![
            (Some("Brick-Column"), Some("Brick-Column"), None),
            (Some("Base-Color"), Some("Base-Color"), Some("Base-Color")),
            (Some("Pipe-Collar"), Some("Pipe-Collar"), None),
            (Some("Wall-col"), Some("Wall-col"), None),
            (Some("Hull-convcolonly"), Some("Hull-convcolonly"), None),
            (Some("Column-col"), Some("Column-col"), Some("StoneMat")),
            (Some("MyMesh-col_Extra"), Some("MyMesh-col_Extra"), None),
            (Some("VisualBox_MatCol"), Some("VisualBox_MatCol"), Some("Metal-col")),
            (Some("NodeOnly-col"), None, None),
            (None, None, Some("Metal-col")),
        ];

        // Node 0 is a non-mesh parent pivot so gltf node index != mesh instance index.
        let mut nodes = vec![json!({
            "name": "RootPivot",
            "children": (1..=cases.len()).collect::<Vec<_>>()
        })];
        let mut meshes = Vec::new();
        let mut materials = Vec::new();

        for (i, (node_n, mesh_n, mat_n)) in cases.iter().enumerate() {
            let mut node_obj = serde_json::Map::new();
            if let Some(n) = node_n {
                node_obj.insert("name".into(), json!(n));
            }
            node_obj.insert("mesh".into(), json!(i));
            nodes.push(Value::Object(node_obj));

            let mut prim = serde_json::Map::new();
            prim.insert("attributes".into(), json!({ "POSITION": 0 }));
            if let Some(mat) = mat_n {
                let mat_idx = materials.len();
                materials.push(json!({ "name": mat }));
                prim.insert("material".into(), json!(mat_idx));
            }
            let mut mesh_obj = serde_json::Map::new();
            if let Some(m) = mesh_n {
                mesh_obj.insert("name".into(), json!(m));
            }
            mesh_obj.insert("primitives".into(), json!([Value::Object(prim)]));
            meshes.push(Value::Object(mesh_obj));
        }

        let doc = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": nodes,
            "meshes": meshes,
            "materials": materials,
            "buffers": [{ "byteLength": bin.len() }],
            "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": bin.len() }],
            "accessors": [{
                "bufferView": 0,
                "componentType": 5126,
                "count": 3,
                "type": "VEC3",
                "min": [0, 0, 0],
                "max": [1, 1, 0]
            }]
        });
        let mut json_chunk = serde_json::to_vec(&doc).unwrap();
        while !json_chunk.len().is_multiple_of(4) {
            json_chunk.push(b' ');
        }
        let total_len = 12 + 8 + json_chunk.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total_len);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total_len as u32).to_le_bytes());
        glb.extend_from_slice(&(json_chunk.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(&json_chunk);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.extend_from_slice(&bin);

        let dir = std::env::temp_dir().join(format!("aether_glb_names_test_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let glb_path = dir.join("challenger_9_cases.glb");
        fs::write(&glb_path, &glb).unwrap();

        let scene = import_asset(&glb_path, &ImportOptions::default()).expect("import glb");
        assert_eq!(scene.parts.len(), cases.len());
        for (i, (exp_node, exp_mesh, _)) in cases.iter().enumerate() {
            assert_eq!(
                scene.parts[i].node_name.as_deref(),
                *exp_node,
                "part {i} ({}) node_name mismatch",
                scene.parts[i].name
            );
            assert_eq!(
                scene.parts[i].mesh_name.as_deref(),
                *exp_mesh,
                "part {i} ({}) mesh_name mismatch",
                scene.parts[i].name
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ktx2_rejects_integer_overflow_dimensions_and_oversize_t5() {
        // Crafted KTX2 with w = 0x8000_0000, h = 0x8000_0000, vk_format = 37 (R8G8B8A8_UNORM), 16B payload
        let payload = [0u8; 16];
        let err = decode_ktx2_uncompressed_format(
            ktx2::Format::R8G8B8A8_UNORM,
            0x8000_0000,
            0x8000_0000,
            &payload,
        )
        .expect_err("0x8000_0000 x 0x8000_0000 must fail");
        assert!(
            err.contains("exceed") || err.contains("overflow"),
            "unexpected KTX2 err: {err}"
        );

        // Also test full KTX2 header container (104-byte header + 16-byte level0 payload)
        let mut ktx = vec![0u8; 120];
        ktx[..12].copy_from_slice(b"\xABKTX 20\xBB\r\n\x1A\n");
        ktx[12..16].copy_from_slice(&37u32.to_le_bytes()); // R8G8B8A8_UNORM
        ktx[16..20].copy_from_slice(&1u32.to_le_bytes());
        ktx[20..24].copy_from_slice(&0x8000_0000u32.to_le_bytes());
        ktx[24..28].copy_from_slice(&0x8000_0000u32.to_le_bytes());
        ktx[36..40].copy_from_slice(&1u32.to_le_bytes()); // levelCount = 1
        ktx[80..88].copy_from_slice(&104u64.to_le_bytes()); // level0 offset
        ktx[88..96].copy_from_slice(&16u64.to_le_bytes()); // level0 length
        assert!(decode_ktx2_bytes(&ktx).is_err());
    }

    #[test]
    fn gltf_external_uri_rejects_path_traversal_and_allows_valid_relative_t5() {
        let dir = std::env::temp_dir().join(format!("aether_uri_trav_test_{}", std::process::id()));
        let sub = dir.join("asset_dir");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(sub.join("textures")).unwrap();
        fs::write(dir.join("outside_secret.txt"), "1.0 2.0 3.0").unwrap();

        // Direct resolve_uri_path traversal checks
        for bad_uri in [
            "../outside_secret.txt",
            "%2e%2e/outside_secret.txt",
            "%2E%2E%5Coutside_secret.txt",
            "textures/../../outside_secret.txt",
            "C:\\Windows\\System32\\drivers\\etc\\hosts",
            "/etc/passwd",
            "file:///etc/passwd",
            "file:foo.bin",
            "c:foo.bin",
            "\\\\server\\share\\x.bin",
            "textures\\..\\..\\x.bin",
            "%2Fetc%2Fpasswd",
            "%43%3A%5Cx.bin",
            "https://example.com/x.bin",
        ] {
            assert!(
                resolve_uri_path(&sub, bad_uri).is_err(),
                "expected Err for traversal URI {bad_uri}"
            );
        }
        assert!(resolve_uri_path(&sub, "textures/albedo.png").is_ok());
        assert!(resolve_uri_path(&sub, "my%20tex.png").is_ok());

        // End-to-end load_gltf_or_glb rejection on ../outside_secret.txt and %2e%2e/outside_secret.txt
        for bad_buf_uri in ["../outside_secret.txt", "%2e%2e/outside_secret.txt"] {
            let gltf_path = sub.join("evil.gltf");
            let doc = json!({
                "asset": { "version": "2.0" },
                "scene": 0,
                "scenes": [{ "nodes": [0] }],
                "nodes": [{ "mesh": 0 }],
                "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
                "buffers": [{ "uri": bad_buf_uri, "byteLength": 36 }],
                "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 36 }],
                "accessors": [{
                    "bufferView": 0,
                    "componentType": 5126,
                    "count": 3,
                    "type": "VEC3",
                    "min": [0, 0, 0],
                    "max": [1, 1, 0]
                }]
            });
            fs::write(&gltf_path, serde_json::to_vec(&doc).unwrap()).unwrap();
            let err = import_asset(&gltf_path, &ImportOptions::default())
                .expect_err(&format!("expected traversal error for {bad_buf_uri}"));
            assert!(
                err.contains("traversal") || err.contains("URI") || err.contains("outside"),
                "unexpected err: {err}"
            );
        }

        // Valid relative URI + data: URI still succeed
        let mut bin = Vec::new();
        for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        fs::write(sub.join("mesh.bin"), &bin).unwrap();
        let valid_gltf = sub.join("good.gltf");
        let good_doc = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "mesh": 0 }],
            "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
            "buffers": [{ "uri": "mesh.bin", "byteLength": bin.len() }],
            "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": bin.len() }],
            "accessors": [{
                "bufferView": 0,
                "componentType": 5126,
                "count": 3,
                "type": "VEC3",
                "min": [0, 0, 0],
                "max": [1, 1, 0]
            }]
        });
        fs::write(&valid_gltf, serde_json::to_vec(&good_doc).unwrap()).unwrap();
        assert!(import_asset(&valid_gltf, &ImportOptions::default()).is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tiled_tmj_and_tmx_reject_non_multiple_of_4_base64_t5() {
        let dir = std::env::temp_dir().join(format!("aether_tiled_b64_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // "AAA=" decodes to 2 bytes (not divisible by 4)
        let bad_tmx = dir.join("bad_b64.tmx");
        fs::write(
            &bad_tmx,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<map version="1.10" orientation="orthogonal" width="1" height="1" tilewidth="16" tileheight="16">
  <layer id="1" name="Ground" width="1" height="1">
    <data encoding="base64">AAA=</data>
  </layer>
</map>"#,
        )
        .unwrap();
        let err_tmx = import_asset(&bad_tmx, &ImportOptions::default()).unwrap_err();
        assert!(err_tmx.contains("multiple of 4"), "{err_tmx}");

        let bad_tmj = dir.join("bad_b64.tmj");
        fs::write(
            &bad_tmj,
            serde_json::to_vec(&json!({
                "type": "map",
                "width": 1,
                "height": 1,
                "tilewidth": 16,
                "tileheight": 16,
                "layers": [{
                    "type": "tilelayer",
                    "name": "Ground",
                    "width": 1,
                    "height": 1,
                    "data": "AAA=",
                    "encoding": "base64"
                }]
            }))
            .unwrap(),
        )
        .unwrap();
        let err_tmj = import_asset(&bad_tmj, &ImportOptions::default()).unwrap_err();
        assert!(err_tmj.contains("multiple of 4"), "{err_tmj}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bmp_rejects_overflow_and_oversized_dimensions_without_panic_or_oom_t5() {
        let make_bmp = |w: i32, h: i32, bpp: u16| -> Vec<u8> {
            let mut bmp = vec![0u8; 54];
            bmp[0..2].copy_from_slice(b"BM");
            bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
            bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
            bmp[18..22].copy_from_slice(&w.to_le_bytes());
            bmp[22..26].copy_from_slice(&h.to_le_bytes());
            bmp[26..28].copy_from_slice(&1u16.to_le_bytes());
            bmp[28..30].copy_from_slice(&bpp.to_le_bytes());
            bmp
        };

        // 0x7FFFFFFF x i32::MIN used to panic with capacity overflow
        let evil_overflow = make_bmp(i32::MAX, i32::MIN, 32);
        assert!(decode_bmp_bytes(&evil_overflow).is_err());
        assert!(decode_image_bytes(&evil_overflow, Some("bmp")).is_err());

        // 100000 x 100000 used to hang allocating 40 GB
        let evil_huge = make_bmp(100_000, 100_000, 32);
        assert!(decode_bmp_bytes(&evil_huge).is_err());
        assert!(decode_image_bytes(&evil_huge, Some("bmp")).is_err());

        // Valid dim but truncated 54B payload must fail before allocating 4096*4096*4
        let evil_trunc = make_bmp(4096, 4096, 32);
        let err = decode_bmp_bytes(&evil_trunc).unwrap_err();
        assert!(err.contains("truncated"), "{err}");
    }

    #[test]
    fn sibling_image_decoders_reject_oversized_headers_before_allocation_t5() {
        // 1) 45B HDR (-Y 100000 +X 100000)
        let evil_hdr = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 100000 +X 100000\n";
        assert!(decode_hdr_bytes(evil_hdr).is_err());
        assert!(decode_image_bytes(evil_hdr, Some("hdr")).is_err());

        // 2) Oversized IHDR PNG (100000 x 100000) with valid CRC32
        fn png_chunk(tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
            fn crc32(bytes: &[u8]) -> u32 {
                let mut crc = 0xFFFF_FFFFu32;
                for &b in bytes {
                    crc ^= b as u32;
                    for _ in 0..8 {
                        let mask = (crc & 1).wrapping_neg();
                        crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
                    }
                }
                !crc
            }
            let mut out = Vec::with_capacity(12 + data.len());
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(tag);
            out.extend_from_slice(data);
            let mut crc_in = Vec::with_capacity(4 + data.len());
            crc_in.extend_from_slice(tag);
            crc_in.extend_from_slice(data);
            out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
            out
        }
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&100_000u32.to_be_bytes());
        ihdr.extend_from_slice(&100_000u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut evil_png = b"\x89PNG\r\n\x1a\n".to_vec();
        evil_png.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
        evil_png.extend_from_slice(&png_chunk(b"IEND", &[]));
        assert!(decode_png_bytes(&evil_png).is_err());
        assert!(decode_image_bytes(&evil_png, Some("png")).is_err());

        // 3) Oversized WebP VP8X (100000 x 100000)
        let mut evil_webp = Vec::new();
        evil_webp.extend_from_slice(b"RIFF");
        evil_webp.extend_from_slice(&22u32.to_le_bytes());
        evil_webp.extend_from_slice(b"WEBP");
        evil_webp.extend_from_slice(b"VP8X");
        evil_webp.extend_from_slice(&10u32.to_le_bytes());
        evil_webp.extend_from_slice(&[0u8; 4]);
        let w_m1 = (100_000u32 - 1).to_le_bytes();
        let h_m1 = (100_000u32 - 1).to_le_bytes();
        evil_webp.extend_from_slice(&w_m1[..3]);
        evil_webp.extend_from_slice(&h_m1[..3]);
        assert!(decode_webp_bytes(&evil_webp).is_err());

        // 4) Minimal truncated/malformed EXR magic must return Err cleanly
        let evil_exr = b"\x76\x2f\x31\x01\x02\x00\x00\x00";
        assert!(decode_exr_bytes(evil_exr).is_err());

        // 5) Oversized JPEG SOF0 (65535 x 65535)
        let evil_jpg: &[u8] = &[
            0xFF, 0xD8,
            0xFF, 0xC0, 0x00, 0x0B, 0x08, 0xFF, 0xFF, 0xFF, 0xFF, 0x01, 0x01, 0x11, 0x00,
            0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00,
            0xFF, 0xD9,
        ];
        assert!(crate::jpeg::decode_jpeg_rgba(evil_jpg).is_err());
    }

    #[test]
    fn ply_rejects_unbounded_vertex_and_face_counts_before_allocation_t5() {
        let dir = std::env::temp_dir().join(format!("aether_ply_oom_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let bad_v = dir.join("evil_vertex.ply");
        fs::write(
            &bad_v,
            "ply\nformat ascii 1.0\nelement vertex 10000000000\nproperty float x\nproperty float y\nproperty float z\nend_header\n",
        )
        .unwrap();
        assert!(import_asset(&bad_v, &ImportOptions::default()).is_err());

        let bad_f = dir.join("evil_face.ply");
        fs::write(
            &bad_f,
            "ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 10000000000\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n",
        )
        .unwrap();
        assert!(import_asset(&bad_f, &ImportOptions::default()).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ext_meshopt_compression_rejects_unbounded_count_and_invalid_stride_t5() {
        let dir = std::env::temp_dir().join(format!("aether_meshopt_oom_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let make_meshopt_glb = |count: u64, byte_stride: u64, byte_length: usize, mode: &str| -> Vec<u8> {
            let doc = json!({
                "asset": { "version": "2.0" },
                "extensionsUsed": ["EXT_meshopt_compression"],
                "scene": 0,
                "scenes": [{ "nodes": [0] }],
                "nodes": [{ "mesh": 0 }],
                "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
                "buffers": [{ "byteLength": 36 }],
                "bufferViews": [{
                    "buffer": 0,
                    "byteOffset": 0,
                    "byteLength": 36,
                    "extensions": {
                        "EXT_meshopt_compression": {
                            "buffer": 0,
                            "byteOffset": 0,
                            "byteLength": byte_length,
                            "byteStride": byte_stride,
                            "count": count,
                            "mode": mode
                        }
                    }
                }],
                "accessors": [{
                    "bufferView": 0,
                    "componentType": 5126,
                    "count": 3,
                    "type": "VEC3",
                    "min": [0, 0, 0],
                    "max": [0, 0, 0]
                }]
            });
            let mut json_bytes = serde_json::to_vec(&doc).unwrap();
            while !json_bytes.len().is_multiple_of(4) {
                json_bytes.push(b' ');
            }
            let bin_bytes = vec![0u8; 36];
            let total_len = 12 + 8 + json_bytes.len() + 8 + bin_bytes.len();
            let mut glb = Vec::with_capacity(total_len);
            glb.extend_from_slice(b"glTF");
            glb.extend_from_slice(&2u32.to_le_bytes());
            glb.extend_from_slice(&(total_len as u32).to_le_bytes());
            glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
            glb.extend_from_slice(b"JSON");
            glb.extend_from_slice(&json_bytes);
            glb.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
            glb.extend_from_slice(b"BIN\0");
            glb.extend_from_slice(&bin_bytes);
            glb
        };

        // 1) ~500B GLB with count=10_000_000_000, byteStride=12, extensionsUsed only (no extensionsRequired)
        let evil_glb = make_meshopt_glb(10_000_000_000, 12, 16, "ATTRIBUTES");
        assert!(evil_glb.len() < 700, "expected ~500B GLB, got {}", evil_glb.len());
        let evil_path = dir.join("evil_meshopt_oom.glb");
        fs::write(&evil_path, &evil_glb).unwrap();
        let err = import_asset(&evil_path, &ImportOptions::default()).unwrap_err();
        assert!(
            err.contains("EXT_meshopt_compression") && (err.contains("exceeds") || err.contains("cap") || err.contains("overflow")),
            "unexpected error for 10B meshopt count: {err}"
        );

        // 2) Compression-ratio bound: 16 encoded bytes requesting 2.4 MB decoded (> 1 MiB budget)
        let ratio_path = dir.join("evil_meshopt_ratio.glb");
        fs::write(&ratio_path, make_meshopt_glb(200_000, 12, 16, "ATTRIBUTES")).unwrap();
        let ratio_err = import_asset(&ratio_path, &ImportOptions::default()).unwrap_err();
        assert!(
            ratio_err.contains("EXT_meshopt_compression") && ratio_err.contains("expansion bound"),
            "unexpected ratio error: {ratio_err}"
        );

        // 3) Invalid byteStride, count=0, empty encoded slice
        for (idx, (cnt, stride, blen, mode)) in [
            (0u64, 12u64, 16usize, "ATTRIBUTES"),
            (3, 3, 16, "ATTRIBUTES"),
            (3, 512, 16, "ATTRIBUTES"),
            (3, 12, 16, "TRIANGLES"),
            (2, 2, 16, "TRIANGLES"),
            (3, 8, 16, "INDICES"),
            (3, 12, 0, "ATTRIBUTES"),
        ]
        .into_iter()
        .enumerate()
        {
            let p = dir.join(format!("evil_meshopt_case_{idx}.glb"));
            fs::write(&p, make_meshopt_glb(cnt, stride, blen, mode)).unwrap();
            let case_err = import_asset(&p, &ImportOptions::default()).unwrap_err();
            assert!(
                case_err.contains("EXT_meshopt_compression"),
                "expected EXT_meshopt_compression Err for case {idx}, got: {case_err}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    fn build_glb_bytes(doc: &Value, bin: &[u8]) -> Vec<u8> {
        let mut json_bytes = serde_json::to_vec(doc).expect("serialize gltf json");
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let mut bin_padded = bin.to_vec();
        while !bin_padded.len().is_multiple_of(4) {
            bin_padded.push(0u8);
        }
        let total_len = 12 + 8 + json_bytes.len() + 8 + bin_padded.len();
        let mut glb = Vec::with_capacity(total_len);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total_len as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(bin_padded.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.extend_from_slice(&bin_padded);
        glb
    }

    fn append_aligned_f32s(bin: &mut Vec<u8>, vals: &[f32]) -> (usize, usize) {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let offset = bin.len();
        for &v in vals {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        (offset, bin.len() - offset)
    }

    fn append_aligned_u16s(bin: &mut Vec<u8>, vals: &[u16]) -> (usize, usize) {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let offset = bin.len();
        for &v in vals {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        (offset, bin.len() - offset)
    }

    #[test]
    fn gltf_glb_imports_dense_and_sparse_morph_targets_defaults_names_and_weight_animations() {
        use aether_core::{morph_and_skin_vertices, MorphDeltaStorage, SkinnedVertex};
        use std::f32::consts::FRAC_PI_2;

        let mut bin = Vec::new();
        // 0: Base positions (4 verts forming a quad on XY plane)
        let bv_pos = append_aligned_f32s(
            &mut bin,
            &[
                0.0, 0.0, 0.0, // v0
                1.0, 0.0, 0.0, // v1
                1.0, 1.0, 0.0, // v2
                0.0, 1.0, 0.0, // v3
            ],
        );
        // 1: Base normals (+Z)
        let bv_nrm = append_aligned_f32s(
            &mut bin,
            &[
                0.0, 0.0, 1.0, // v0
                0.0, 0.0, 1.0, // v1
                0.0, 0.0, 1.0, // v2
                0.0, 0.0, 1.0, // v3
            ],
        );
        // 2: Base tangents (+X, w=+1)
        let bv_tan = append_aligned_f32s(
            &mut bin,
            &[
                1.0, 0.0, 0.0, 1.0, // v0
                1.0, 0.0, 0.0, 1.0, // v1
                1.0, 0.0, 0.0, 1.0, // v2
                1.0, 0.0, 0.0, 1.0, // v3
            ],
        );
        // 3: Indices (2 triangles)
        let bv_idx = append_aligned_u16s(&mut bin, &[0, 1, 2, 0, 2, 3]);
        // 4: JOINTS_0 (v0,v3 -> joint 0; v1,v2 -> joint 1)
        let bv_joints = append_aligned_u16s(
            &mut bin,
            &[0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0],
        );
        // 5: WEIGHTS_0
        let bv_weights = append_aligned_f32s(
            &mut bin,
            &[
                1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0,
            ],
        );
        // 6: Inverse bind matrices (2 * MAT4 identity)
        let id = Mat4::IDENTITY.to_cols_array();
        let mut ibms = Vec::with_capacity(32);
        ibms.extend_from_slice(&id);
        ibms.extend_from_slice(&id);
        let bv_ibms = append_aligned_f32s(&mut bin, &ibms);

        // 7..9: Target 0 ("Stretch") DENSE POSITION, NORMAL, TANGENT deltas
        let bv_t0_pos = append_aligned_f32s(
            &mut bin,
            &[
                0.0, 0.0, 0.0, // v0
                0.5, 0.0, 0.0, // v1: +0.5 along +X
                0.5, 0.0, 0.0, // v2: +0.5 along +X
                0.0, 0.0, 0.0, // v3
            ],
        );
        let bv_t0_nrm = append_aligned_f32s(
            &mut bin,
            &[
                0.0, 0.0, 0.0, // v0
                1.0, 0.0, 0.0, // v1
                1.0, 0.0, 0.0, // v2
                0.0, 0.0, 0.0, // v3
            ],
        );
        let bv_t0_tan = append_aligned_f32s(
            &mut bin,
            &[
                0.0, 0.0, 0.0, // v0
                0.0, 0.5, 0.0, // v1
                0.0, 0.5, 0.0, // v2
                0.0, 0.0, 0.0, // v3
            ],
        );

        // 10..12: Target 1 ("SparsePeak") SPARSE-ONLY POSITION and NORMAL (vertices 1 and 3)
        let bv_t1_sparse_idx = append_aligned_u16s(&mut bin, &[1, 3]);
        let bv_t1_sparse_pos = append_aligned_f32s(&mut bin, &[0.0, 0.25, 0.0, 0.0, 0.0, 0.75]);
        let bv_t1_sparse_nrm = append_aligned_f32s(&mut bin, &[0.0, 1.0, 0.0, 0.0, -1.0, 0.0]);

        // 13..15: Anim 0 ("BoneAndLinearMorph") times [0, 1], bone1 rot [I, rotZ(+90 deg)], morph weights [0,0 -> 1,0.5]
        let bv_a0_times = append_aligned_f32s(&mut bin, &[0.0, 1.0]);
        let q0 = Quat::IDENTITY;
        let q1 = Quat::from_rotation_z(FRAC_PI_2);
        let bv_a0_rot = append_aligned_f32s(
            &mut bin,
            &[q0.x, q0.y, q0.z, q0.w, q1.x, q1.y, q1.z, q1.w],
        );
        let bv_a0_w = append_aligned_f32s(&mut bin, &[0.0, 0.0, 1.0, 0.5]);

        // 16..17: Anim 1 ("StepMorphOnly") times [0, 0.5, 1.0], STEP weights
        let bv_a1_times = append_aligned_f32s(&mut bin, &[0.0, 0.5, 1.0]);
        let bv_a1_w = append_aligned_f32s(&mut bin, &[0.0, 1.0, 0.8, 0.2, 0.4, 0.6]);

        // 18..19: Anim 2 ("CubicSplineMorph") times [0, 2], CUBICSPLINE [a0(2), v0(2), b0(2), a1(2), v1(2), b1(2)]
        let bv_a2_times = append_aligned_f32s(&mut bin, &[0.0, 2.0]);
        let bv_a2_w = append_aligned_f32s(
            &mut bin,
            &[
                0.0, 0.0, // a0 (unused)
                0.0, 0.2, // v0
                1.5, 0.0, // b0
                -0.5, 0.0, // a1
                1.0, 0.8, // v1
                0.0, 0.0, // b1 (unused)
            ],
        );

        let bvs = [
            bv_pos,
            bv_nrm,
            bv_tan,
            bv_idx,
            bv_joints,
            bv_weights,
            bv_ibms,
            bv_t0_pos,
            bv_t0_nrm,
            bv_t0_tan,
            bv_t1_sparse_idx,
            bv_t1_sparse_pos,
            bv_t1_sparse_nrm,
            bv_a0_times,
            bv_a0_rot,
            bv_a0_w,
            bv_a1_times,
            bv_a1_w,
            bv_a2_times,
            bv_a2_w,
        ];
        let buffer_views: Vec<Value> = bvs
            .iter()
            .map(|&(off, len)| json!({ "buffer": 0, "byteOffset": off, "byteLength": len }))
            .collect();

        let doc = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0, 1] }],
            "nodes": [
                { "name": "MorphQuad", "mesh": 0, "skin": 0 },
                { "name": "Root", "children": [2] },
                { "name": "Tip" }
            ],
            "skins": [{
                "inverseBindMatrices": 6,
                "joints": [1, 2]
            }],
            "meshes": [{
                "name": "MorphQuadMesh",
                "weights": [0.2, 0.5],
                "extras": { "targetNames": ["Stretch", "SparsePeak"] },
                "primitives": [{
                    "attributes": {
                        "POSITION": 0,
                        "NORMAL": 1,
                        "TANGENT": 2,
                        "JOINTS_0": 4,
                        "WEIGHTS_0": 5
                    },
                    "indices": 3,
                    "targets": [
                        { "POSITION": 7, "NORMAL": 8, "TANGENT": 9 },
                        { "POSITION": 10, "NORMAL": 11 }
                    ]
                }]
            }],
            "animations": [
                {
                    "name": "BoneAndLinearMorph",
                    "samplers": [
                        { "input": 12, "interpolation": "LINEAR", "output": 13 },
                        { "input": 12, "interpolation": "LINEAR", "output": 14 }
                    ],
                    "channels": [
                        { "sampler": 0, "target": { "node": 2, "path": "rotation" } },
                        { "sampler": 1, "target": { "node": 0, "path": "weights" } }
                    ]
                },
                {
                    "name": "StepMorphOnly",
                    "samplers": [
                        { "input": 15, "interpolation": "STEP", "output": 16 }
                    ],
                    "channels": [
                        { "sampler": 0, "target": { "node": 0, "path": "weights" } }
                    ]
                },
                {
                    "name": "CubicSplineMorph",
                    "samplers": [
                        { "input": 17, "interpolation": "CUBICSPLINE", "output": 18 }
                    ],
                    "channels": [
                        { "sampler": 0, "target": { "node": 0, "path": "weights" } }
                    ]
                }
            ],
            "buffers": [{ "byteLength": bin.len() }],
            "bufferViews": buffer_views,
            "accessors": [
                // 0: POSITION
                { "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0,0,0], "max": [1,1,0] },
                // 1: NORMAL
                { "bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3" },
                // 2: TANGENT
                { "bufferView": 2, "componentType": 5126, "count": 4, "type": "VEC4" },
                // 3: INDICES
                { "bufferView": 3, "componentType": 5123, "count": 6, "type": "SCALAR" },
                // 4: JOINTS_0
                { "bufferView": 4, "componentType": 5123, "count": 4, "type": "VEC4" },
                // 5: WEIGHTS_0
                { "bufferView": 5, "componentType": 5126, "count": 4, "type": "VEC4" },
                // 6: IBMs
                { "bufferView": 6, "componentType": 5126, "count": 2, "type": "MAT4" },
                // 7: Target 0 POSITION (dense)
                { "bufferView": 7, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0,0,0], "max": [0.5,0,0] },
                // 8: Target 0 NORMAL (dense)
                { "bufferView": 8, "componentType": 5126, "count": 4, "type": "VEC3" },
                // 9: Target 0 TANGENT (dense)
                { "bufferView": 9, "componentType": 5126, "count": 4, "type": "VEC3" },
                // 10: Target 1 POSITION (sparse-only, no bufferView!)
                {
                    "componentType": 5126,
                    "count": 4,
                    "type": "VEC3",
                    "min": [0,0,0],
                    "max": [0,0.25,0.75],
                    "sparse": {
                        "count": 2,
                        "indices": { "bufferView": 10, "componentType": 5123 },
                        "values": { "bufferView": 11 }
                    }
                },
                // 11: Target 1 NORMAL (sparse-only, no bufferView!)
                {
                    "componentType": 5126,
                    "count": 4,
                    "type": "VEC3",
                    "sparse": {
                        "count": 2,
                        "indices": { "bufferView": 10, "componentType": 5123 },
                        "values": { "bufferView": 12 }
                    }
                },
                // 12: Anim 0 times
                { "bufferView": 13, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0.0], "max": [1.0] },
                // 13: Anim 0 bone rotations
                { "bufferView": 14, "componentType": 5126, "count": 2, "type": "VEC4" },
                // 14: Anim 0 morph weights (2 frames * 2 targets = 4)
                { "bufferView": 15, "componentType": 5126, "count": 4, "type": "SCALAR" },
                // 15: Anim 1 times
                { "bufferView": 16, "componentType": 5126, "count": 3, "type": "SCALAR", "min": [0.0], "max": [1.0] },
                // 16: Anim 1 STEP morph weights (3 frames * 2 targets = 6)
                { "bufferView": 17, "componentType": 5126, "count": 6, "type": "SCALAR" },
                // 17: Anim 2 times
                { "bufferView": 18, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0.0], "max": [2.0] },
                // 18: Anim 2 CUBICSPLINE morph weights (2 frames * 3 * 2 targets = 12)
                { "bufferView": 19, "componentType": 5126, "count": 12, "type": "SCALAR" }
            ]
        });

        let glb = build_glb_bytes(&doc, &bin);
        let dir = std::env::temp_dir().join(format!(
            "aether_morph_glb_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("morph_anim.glb");
        fs::write(&path, &glb).unwrap();

        let scene = import_asset(&path, &ImportOptions::default()).expect("import morph_anim.glb");
        let scene_repeat =
            import_asset(&path, &ImportOptions::default()).expect("deterministic re-import");

        // Names, counts, and default weights.
        assert_eq!(scene.morph_target_count, 2);
        assert_eq!(
            scene.morph_target_names,
            vec!["Stretch".to_string(), "SparsePeak".to_string()]
        );
        assert_eq!(scene.morph_target_sets.len(), 1);
        assert_eq!(scene.morph_target_sets, scene_repeat.morph_target_sets);

        let morphs = scene.primary_morph_targets().expect("primary morph target set");
        assert_eq!(morphs.vertex_count, 4);
        assert_eq!(morphs.len(), 2);
        assert_eq!(morphs.target_names(), vec!["Stretch", "SparsePeak"]);
        assert_eq!(morphs.default_weights(), vec![0.2, 0.5]);

        // Target 0: Dense POSITION + NORMAL + TANGENT deltas.
        match &morphs.targets[0].deltas {
            MorphDeltaStorage::Dense(d) => {
                assert_eq!(d.positions.len(), 4);
                assert_eq!(d.positions[1], [0.5, 0.0, 0.0]);
                assert_eq!(d.normals[1], [1.0, 0.0, 0.0]);
                assert_eq!(d.tangents[1], [0.0, 0.5, 0.0]);
            }
            other => panic!("expected Dense deltas for Target 0, got {other:?}"),
        }

        // Target 1: Sparse-only POSITION + NORMAL deltas (only vertices 1 and 3 stored!).
        match &morphs.targets[1].deltas {
            MorphDeltaStorage::Sparse(s) => {
                assert_eq!(s.len(), 2);
                assert_eq!(s[0].vertex_index, 1);
                assert_eq!(s[0].position, [0.0, 0.25, 0.0]);
                assert_eq!(s[0].normal, [0.0, 1.0, 0.0]);
                assert_eq!(s[1].vertex_index, 3);
                assert_eq!(s[1].position, [0.0, 0.0, 0.75]);
                assert_eq!(s[1].normal, [0.0, -1.0, 0.0]);
            }
            other => panic!("expected Sparse deltas for Target 1, got {other:?}"),
        }

        // All 3 animation clips imported (1 bone+morph + 2 morph-only clips).
        assert_eq!(scene.animations.len(), 3);
        assert_eq!(scene.animations[0].name, "BoneAndLinearMorph");
        assert_eq!(scene.animations[0].channels.len(), 1);
        assert_eq!(scene.animations[0].morph_tracks.len(), 1);
        assert_eq!(scene.animations[0].morph_tracks[0].interpolation, Interpolation::Linear);
        assert_eq!(scene.animations[0].morph_tracks[0].target_names, vec!["Stretch", "SparsePeak"]);

        // End-to-end morph-then-skin on the imported GLB at t = 1.0 of BoneAndLinearMorph:
        // At t = 1.0: bone 1 rotates +90 deg around Z; morph weights = [1.0, 0.5].
        // Vertex 1 bind pos = (1, 0, 0), bound 100% to bone 1.
        // Morphed bind pos = (1, 0, 0) + 1.0*(0.5, 0, 0) + 0.5*(0, 0.25, 0) = (1.5, 0.125, 0).
        // After rotZ(+90 deg): (-0.125, 1.5, 0).
        let skel = scene.to_skeleton();
        let clip0 = &scene.animations[0];
        let poses_end = clip0.sample_clamped(&skel, 1.0);
        let skin_mats = skel.compute_skin_matrices(&poses_end);
        let weights_end = clip0.sample_morph_weights_for_set_clamped(morphs, 1.0);
        assert!((weights_end[0] - 1.0).abs() < 1e-5);
        assert!((weights_end[1] - 0.5).abs() < 1e-5);

        let part = &scene.parts[0];
        let skinned_verts: Vec<SkinnedVertex> = part
            .bind_vertices
            .iter()
            .enumerate()
            .map(|(i, v)| SkinnedVertex {
                position: v.position,
                normal: v.normal,
                joints: part.skin_joints[i],
                weights: part.skin_weights[i],
            })
            .collect();
        let final_v = morph_and_skin_vertices(&skinned_verts, morphs, &weights_end, &skin_mats);
        assert!((final_v[1].0[0] + 0.125).abs() < 1e-4, "v1={:?}", final_v[1].0);
        assert!((final_v[1].0[1] - 1.5).abs() < 1e-4, "v1={:?}", final_v[1].0);
        assert!(final_v[1].0[2].abs() < 1e-4, "v1={:?}", final_v[1].0);

        // Clip 1: STEP morph-only animation.
        let clip1 = &scene.animations[1];
        assert_eq!(clip1.name, "StepMorphOnly");
        assert!(clip1.channels.is_empty());
        assert_eq!(clip1.morph_tracks[0].interpolation, Interpolation::Step);
        assert_eq!(clip1.sample_morph_weights_clamped(0.25), vec![0.0, 1.0]);
        assert_eq!(clip1.sample_morph_weights_clamped(0.5), vec![0.8, 0.2]);

        // Clip 2: CUBICSPLINE morph-only animation (glTF 2.0 Appendix C).
        let clip2 = &scene.animations[2];
        assert_eq!(clip2.name, "CubicSplineMorph");
        assert_eq!(clip2.morph_tracks[0].interpolation, Interpolation::CubicSpline);
        let cubic_at_05 = clip2.sample_morph_weights_clamped(0.5);
        assert!(
            (cubic_at_05[0] - 0.625).abs() < 1e-5,
            "cubic_at_05={cubic_at_05:?}"
        );
        // Target 1 has zero tangents, v0=0.2, v1=0.8 at s=0.25 => 0.2 + 0.6*(3/16 - 2/64) = 0.29375.
        assert!(
            (cubic_at_05[1] - 0.29375).abs() < 1e-5,
            "cubic_at_05={cubic_at_05:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gltf_glb_node_weights_override_and_sparse_over_dense_accessor() {
        let mut bin = Vec::new();
        let bv_pos = append_aligned_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        let bv_t0_base =
            append_aligned_f32s(&mut bin, &[0.1, 0.0, 0.0, 0.1, 0.0, 0.0, 0.1, 0.0, 0.0]);
        let bv_t0_sidx = append_aligned_u16s(&mut bin, &[1]);
        let bv_t0_sval = append_aligned_f32s(&mut bin, &[0.9, 0.2, 0.0]);

        let bvs = [bv_pos, bv_t0_base, bv_t0_sidx, bv_t0_sval];
        let buffer_views: Vec<Value> = bvs
            .iter()
            .map(|&(off, len)| json!({ "buffer": 0, "byteOffset": off, "byteLength": len }))
            .collect();

        let doc = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "name": "OverrideNode", "mesh": 0, "weights": [0.75] }],
            "meshes": [{
                "name": "TriMesh",
                "weights": [0.1],
                "extras": { "targetNames": ["SparseOverDense"] },
                "primitives": [{
                    "attributes": { "POSITION": 0 },
                    "targets": [{ "POSITION": 1 }]
                }]
            }],
            "buffers": [{ "byteLength": bin.len() }],
            "bufferViews": buffer_views,
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,0,0], "max": [1,1,0] },
                {
                    "bufferView": 1,
                    "componentType": 5126,
                    "count": 3,
                    "type": "VEC3",
                    "min": [0.1,0,0],
                    "max": [0.9,0.2,0],
                    "sparse": {
                        "count": 1,
                        "indices": { "bufferView": 2, "componentType": 5123 },
                        "values": { "bufferView": 3 }
                    }
                }
            ]
        });

        let glb = build_glb_bytes(&doc, &bin);
        let dir = std::env::temp_dir().join(format!(
            "aether_morph_override_glb_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sparse_override.glb");
        fs::write(&path, &glb).unwrap();

        let scene = import_asset(&path, &ImportOptions::default()).expect("import sparse_override.glb");
        let morphs = scene.primary_morph_targets().expect("morph set");
        assert_eq!(morphs.default_weights(), vec![0.75]);
        match &morphs.targets[0].deltas {
            aether_core::MorphDeltaStorage::Dense(d) => {
                assert_eq!(d.positions[0], [0.1, 0.0, 0.0]);
                assert_eq!(d.positions[1], [0.9, 0.2, 0.0]);
                assert_eq!(d.positions[2], [0.1, 0.0, 0.0]);
            }
            other => panic!("expected Dense (sparse-over-dense), got {other:?}"),
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
