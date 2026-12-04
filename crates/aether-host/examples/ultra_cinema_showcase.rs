//! Aether Engine — Ultra-Photoreal Cinema & Hardware Path-Tracing Limit-Push Showcase.
//!
//! Pushes the NVIDIA RTX 5060 Ti (DX12 DXR 1.1) across every next-gen rendering subsystem:
//! - Progressive 4-Bounce Hardware Ray-Traced Path Tracer (Heitz GGX VNDF + Cosine MIS + NEE on every bounce)
//! - True Hardware-Ray-Traced Volumetric God-Rays & Shadowed Atmospheric Scattering (24-step TLAS ray-march)
//! - True Hardware-Ray-Traced Micro-Contact AO (8-ray RTAO + Jimenez Multi-Bounce Colored Crevice AO)
//! - Linear-HDR Cinema Post Pipeline (5-Mip Karis Bloom + Anamorphic Lens Glare + Troy Sobotka AgX + Clarity + Grain)
//! - Zero-Cost Micro-Detail Fabric Sheen & Pore/Weave Bump + DSLR-Color-Matched Real Human Soldiers (60k tris/2K PBR)
//!
//! Usage:
//!   ultra_cinema_showcase                 # Live interactive DX12 Ultra Cinema desktop window
//!   ultra_cinema_showcase --capture-ultra # Capture 4x flagship 4K renders + measure real-time & PT throughput

use aether_core::{VrHeadsetPreset, VrPose6D, VrSession};
use aether_host::asset_import::{
    import_asset, ChannelConvention, DecodedImage, ImportOptions, ImportedScene,
};
use aether_render::{
    build_photoreal_campfire_hearth, build_photoreal_sandbag_bunker,
    build_photoreal_shelter_cabin, preferred_instance_descriptor, synthesize_pbr_material, Camera,
    CinemaPostConfig, ClearColor, HdrEnvironment, IndexedMaterial, IndexedMesh, Light,
    MaterialExtras, MeshInstance, ParticleGpu, ParticleStreakGpu, PathTracerConfig, PbrTextureSet,
    PhotorealMaterialKind, PointLight, ProceduralBuildingPart, Renderer, RgbaMap, RtaoConfig,
    SurfaceRenderer, TangentNormalMap, TemporalInstance, ToneMap, Vertex, VolumetricRtConfig,
    vr::{VrOpticsConfig, VrOutputMode, VrStereoCompositor},
};
use glam::{Mat3, Mat4, Quat, Vec3};
use image::{codecs::hdr::HdrDecoder, ColorType, ImageDecoder};
use serde_json::json;
use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::io::{BufWriter, Cursor};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct OwnedPart {
    mesh: IndexedMesh,
    texcoords: Vec<[f32; 2]>,
    tangents: Vec<[f32; 4]>,
    base_color: Option<usize>,
    metallic_roughness: Option<usize>,
    emissive: Option<usize>,
    normal: Option<usize>,
    normal_scale: f32,
    alpha_cutoff: f32,
    double_sided: bool,
    alpha_blend: bool,
    extras: MaterialExtras,
}

struct UltraSceneAssembler {
    images: Vec<DecodedImage>,
    parts: Vec<OwnedPart>,
    instances: Vec<TemporalInstance>,
    next_id: u64,
}

impl UltraSceneAssembler {
    fn new() -> Self {
        Self {
            images: Vec::new(),
            parts: Vec::new(),
            instances: Vec::new(),
            next_id: 1,
        }
    }

    fn add_images(&mut self, imgs: &[DecodedImage]) -> usize {
        let base = self.images.len();
        self.images.extend_from_slice(imgs);
        base
    }

    #[allow(clippy::too_many_arguments)]
    fn add_asset(
        &mut self,
        scene: &ImportedScene,
        img_base: usize,
        local_xf: Mat4,
        pos: Vec3,
        yaw: f32,
        skip: &[&str],
        extras_override: Option<MaterialExtras>,
    ) -> Range<usize> {
        let start = self.instances.len();
        let nrm_mat = Mat3::from_mat4(local_xf).inverse().transpose();
        for p in &scene.parts {
            let low = p.name.to_ascii_lowercase();
            if skip.iter().any(|s| low.contains(s)) {
                continue;
            }
            let verts = p
                .mesh
                .vertices
                .iter()
                .map(|v| {
                    let pos_v = local_xf.transform_point3(Vec3::from_array(v.position));
                    let n = (nrm_mat * Vec3::from_array(v.normal)).normalize_or_zero();
                    let n = if n.length_squared() < 1e-6 { Vec3::Y } else { n };
                    Vertex { position: pos_v.to_array(), normal: n.to_array() }
                })
                .collect();
            let tangents = p
                .tangents
                .iter()
                .map(|t| {
                    let tv = (nrm_mat * Vec3::new(t[0], t[1], t[2])).normalize_or_zero();
                    let tv = if tv.length_squared() < 1e-6 { Vec3::X } else { tv };
                    [tv.x, tv.y, tv.z, t[3]]
                })
                .collect();
            let mut extras = extras_override
                .unwrap_or_else(|| ImportedScene::infer_material_extras(&p.name));
            // Subtle micro-detail normal grain on stone/arch/fabric when not explicitly set
            if extras.detail_bump == 0.0 && extras.water_strength == 0.0 && extras.hair_strength == 0.0 {
                if low.contains("fabric") || low.contains("curtain") || low.contains("flag") {
                    extras.sheen_strength = 0.42;
                    extras.detail_bump = 0.22;
                } else if low.contains("stone") || low.contains("brick") || low.contains("wall") || low.contains("column") {
                    extras.detail_bump = 0.16;
                }
            }
            self.parts.push(OwnedPart {
                mesh: IndexedMesh {
                    vertices: verts,
                    indices: p.mesh.indices.clone(),
                    emission: p.mesh.emission,
                },
                texcoords: p.texcoords.clone(),
                tangents,
                base_color: p.base_color.map(|i| img_base + i),
                metallic_roughness: p.metallic_roughness.map(|i| img_base + i),
                emissive: p.emissive.map(|i| img_base + i),
                normal: p.normal.map(|i| img_base + i),
                normal_scale: p.normal_scale,
                alpha_cutoff: p.alpha_cutoff,
                double_sided: p.double_sided,
                alpha_blend: p.alpha_blend,
                extras,
            });
            let id = self.next_id;
            self.next_id += 1;
            self.instances.push(TemporalInstance {
                id,
                mesh: MeshInstance {
                    position: pos.to_array(),
                    scale: 1.0,
                    yaw,
                    albedo: p.base_color_factor,
                    metallic: p.metallic_factor,
                    roughness: p.roughness_factor,
                },
            });
        }
        start..self.instances.len()
    }

    fn add_building(
        &mut self,
        parts: &[ProceduralBuildingPart],
        mats: &HashMap<PhotorealMaterialKind, (usize, usize, usize, MaterialExtras)>,
    ) {
        for bp in parts {
            let &(alb, nrm, mr, mut extras) = mats.get(&bp.material).expect("cached mat");
            if bp.material == PhotorealMaterialKind::BurlapSandbag {
                extras.sheen_strength = 0.35;
                extras.detail_bump = 0.28;
            } else {
                extras.detail_bump = 0.20;
            }
            self.parts.push(OwnedPart {
                mesh: bp.mesh.clone(),
                texcoords: bp.texcoords.clone(),
                tangents: bp.tangents.clone(),
                base_color: Some(alb),
                metallic_roughness: Some(mr),
                emissive: None,
                normal: Some(nrm),
                normal_scale: 1.0,
                alpha_cutoff: 0.0,
                double_sided: false,
                alpha_blend: false,
                extras,
            });
            let id = self.next_id;
            self.next_id += 1;
            self.instances.push(TemporalInstance {
                id,
                mesh: MeshInstance {
                    position: [0.0; 3],
                    scale: 1.0,
                    yaw: 0.0,
                    albedo: [1.0; 3],
                    metallic: 1.0,
                    roughness: 1.0,
                },
            });
        }
    }

    fn upload(&self, renderer: &mut Renderer) -> Result<(), Box<dyn Error>> {
        let meshes: Vec<IndexedMesh> = self.parts.iter().map(|p| p.mesh.clone()).collect();
        let extras: Vec<MaterialExtras> = self.parts.iter().map(|p| p.extras).collect();
        let img = |idx: Option<usize>| -> Option<RgbaMap<'_>> {
            idx.and_then(|i| self.images.get(i)).map(|d| RgbaMap {
                width: d.width,
                height: d.height,
                rgba: &d.rgba,
            })
        };
        let mats: Vec<Option<IndexedMaterial<'_>>> = self
            .parts
            .iter()
            .map(|p| {
                if p.texcoords.len() != p.mesh.vertices.len() {
                    return None;
                }
                let textures = PbrTextureSet {
                    texcoords: &p.texcoords,
                    base_color: img(p.base_color),
                    metallic_roughness: img(p.metallic_roughness),
                    emissive: img(p.emissive),
                };
                let normal_map = p.normal.and_then(|ni| {
                    (p.tangents.len() == p.mesh.vertices.len()).then(|| TangentNormalMap {
                        map: img(Some(ni)).unwrap(),
                        tangents: &p.tangents,
                        scale: p.normal_scale,
                    })
                });
                Some(IndexedMaterial {
                    textures,
                    normal_map,
                    alpha_cutoff: p.alpha_cutoff,
                    double_sided: p.double_sided,
                    alpha_blend: p.alpha_blend,
                })
            })
            .collect();
        renderer.set_indexed_materials_with_extras(&meshes, &mats, &extras)?;
        Ok(())
    }
}

type HdrImage = (u32, u32, Vec<[f32; 3]>);
type CombatWorldResult = (Vec<TemporalInstance>, Option<Range<usize>>, usize);

fn load_hdr(path: &Path) -> Result<HdrImage, Box<dyn Error>> {
    let bytes = fs::read(path)?;
    let dec = HdrDecoder::new(Cursor::new(bytes))?;
    if dec.color_type() != ColorType::Rgb32F {
        return Err("expected Rgb32F HDR".into());
    }
    let (w, h) = dec.dimensions();
    let mut raw = vec![0u8; dec.total_bytes() as usize];
    dec.read_image(&mut raw)?;
    let fl: &[f32] = bytemuck::cast_slice(&raw);
    Ok((w, h, fl.as_chunks::<3>().0.iter().map(|c| [c[0].max(0.0), c[1].max(0.0), c[2].max(0.0)]).collect()))
}

fn save_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), Box<dyn Error>> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    let f = fs::File::create(path)?;
    let mut enc = png::Encoder::new(BufWriter::new(f), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(rgba)?;
    Ok(())
}

fn mean_luma(rgba: &[u8]) -> f64 {
    let mut sum = 0.0f64;
    let mut n = 0usize;
    for px in rgba.as_chunks::<4>().0 {
        sum += f64::from(px[0]) * 0.2126 + f64::from(px[1]) * 0.7152 + f64::from(px[2]) * 0.0722;
        n += 1;
    }
    sum / n.max(1) as f64
}

struct UltraAssets {
    sponza: ImportedScene,
    us_stand: ImportedScene,
    us_kneel: ImportedScene,
    opfor_stand: ImportedScene,
    barrel: ImportedScene,
    akm: ImportedScene,
    hdr: (u32, u32, Vec<[f32; 3]>),
}

fn load_assets() -> Result<UltraAssets, Box<dyn Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sponza_path = root.join("../evidence/sponza-source/Sponza.gltf");
    let hdr_path = root.join("../evidence/unreal-sponza-traversal/Input/Courtyard.hdr");
    let human_dir = root.join("../evidence/human-assets");
    let soldier_dir = root.join("../evidence/real-soldiers");
    let akm_path_buf = std::env::var_os("AETHER_AKM_GLB")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("assets/AKM.glb"));
    let akm_path = akm_path_buf.as_path();
    let opts = ImportOptions {
        convention: ChannelConvention::Gltf,
        max_texture_dim: 2048,
        ..ImportOptions::default()
    };
    Ok(UltraAssets {
        sponza: import_asset(&sponza_path, &opts)?,
        us_stand: import_asset(&soldier_dir.join("RealSoldier_US_Stand.glb"), &opts)?,
        us_kneel: import_asset(&soldier_dir.join("RealSoldier_US_Kneel.glb"), &opts)?,
        opfor_stand: import_asset(&soldier_dir.join("RealSoldier_Opfor_Stand.glb"), &opts)?,
        barrel: import_asset(&human_dir.join("ExplodingBarrel_png.glb"), &opts)?,
        akm: import_asset(akm_path, &opts)?,
        hdr: load_hdr(&hdr_path)?,
    })
}

fn build_combat_world(
    renderer: &mut Renderer,
    a: &UltraAssets,
    include_vr_akm: bool,
) -> Result<CombatWorldResult, Box<dyn Error>> {
    let mut asm = UltraSceneAssembler::new();
    let i_sp = asm.add_images(&a.sponza.images);
    let i_us = asm.add_images(&a.us_stand.images);
    let i_uk = asm.add_images(&a.us_kneel.images);
    let i_op = asm.add_images(&a.opfor_stand.images);
    let i_br = asm.add_images(&a.barrel.images);
    let i_ak = asm.add_images(&a.akm.images);

    let mut mat_cache = HashMap::new();
    for (idx, kind) in [
        PhotorealMaterialKind::WeatheredTimber,
        PhotorealMaterialKind::MasonryStone,
        PhotorealMaterialKind::CorrugatedSteel,
        PhotorealMaterialKind::BurlapSandbag,
    ]
    .into_iter()
    .enumerate()
    {
        let tex = synthesize_pbr_material(kind, 256, 950 + idx as u32);
        let alb = asm.images.len();
        asm.images.push(DecodedImage { width: tex.width, height: tex.height, rgba: tex.albedo_rgba });
        let nrm = asm.images.len();
        asm.images.push(DecodedImage { width: tex.width, height: tex.height, rgba: tex.normal_rgba });
        let mr = asm.images.len();
        asm.images.push(DecodedImage { width: tex.width, height: tex.height, rgba: tex.metallic_roughness_rgba });
        mat_cache.insert(kind, (alb, nrm, mr, tex.extras));
    }

    asm.add_asset(&a.sponza, i_sp, Mat4::IDENTITY, Vec3::ZERO, 0.0, &[], None);
    asm.add_building(&build_photoreal_shelter_cabin([1.6, 0.0, -1.55], -0.18, 2.35, 1.75, 2.30), &mat_cache);
    asm.add_building(&build_photoreal_sandbag_bunker([-3.2, 0.0, -0.85], 1.38, 4, 3), &mat_cache);
    asm.add_building(&build_photoreal_sandbag_bunker([3.4, 0.0, 0.72], -1.42, 4, 3), &mat_cache);
    asm.add_building(&build_photoreal_campfire_hearth([-1.8, 0.0, 1.25]), &mat_cache);

    let bh = (a.barrel.bounds_max[1] - a.barrel.bounds_min[1]).max(1e-3);
    let bxf = Mat4::from_scale(Vec3::splat(0.92 / bh))
        * Mat4::from_translation(Vec3::new(
            -(a.barrel.bounds_min[0] + a.barrel.bounds_max[0]) * 0.5,
            -a.barrel.bounds_min[1],
            -(a.barrel.bounds_min[2] + a.barrel.bounds_max[2]) * 0.5,
        ));
    asm.add_asset(&a.barrel, i_br, bxf, Vec3::new(-2.85, 0.0, 0.15), 0.4, &[], None);
    asm.add_asset(&a.barrel, i_br, bxf, Vec3::new(3.15, 0.0, -0.35), -0.9, &[], None);

    let fabric_extras = Some(MaterialExtras::tactical_fabric());
    let ops: [(u8, Vec3, f32); 5] = [
        (1, Vec3::new(-3.75, 0.0, -0.78),  1.35),
        (0, Vec3::new(-3.25, 0.0,  1.02),  1.12),
        (2, Vec3::new( 3.95, 0.0,  0.65), -1.48),
        (2, Vec3::new( 3.10, 0.0, -0.92), -1.65),
        (1, Vec3::new( 5.35, 4.55, -2.30), -1.35),
    ];
    for (kind, pos, yaw) in ops {
        let (sc, img) = match kind {
            0 => (&a.us_stand, i_us),
            1 => (&a.us_kneel, i_uk),
            _ => (&a.opfor_stand, i_op),
        };
        asm.add_asset(sc, img, Mat4::IDENTITY, pos, yaw, &[], fabric_extras);
    }

    let vr_weapon = if include_vr_akm {
        let gun_to_plus_z = Mat4::from_rotation_y(-std::f32::consts::FRAC_PI_2);
        let skip_fx = ["casingfx", "trailfx", "fxbrass", "fxtracer"];
        let vr_vm_xf = Mat4::from_rotation_x(-0.02) * gun_to_plus_z * Mat4::from_scale(Vec3::splat(1.02));
        Some(asm.add_asset(
            &a.akm,
            i_ak,
            vr_vm_xf,
            Vec3::new(-5.1, 1.34, 0.05),
            std::f32::consts::FRAC_PI_2,
            &skip_fx,
            None,
        ))
    } else {
        None
    };

    let tris: usize = asm.parts.iter().map(|p| p.mesh.indices.len() / 3).sum();
    asm.upload(renderer)?;
    renderer.set_hdr_environment(Some(HdrEnvironment {
        width: a.hdr.0,
        height: a.hdr.1,
        rgb: &a.hdr.2,
    }))?;
    renderer.set_clear(ClearColor { r: 0.0, g: 0.0, b: 0.0, a: 1.0 });
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    renderer.set_tone_map(ToneMap::AgX);
    let _ = renderer.set_exposure(1.0);
    let _ = renderer.set_sun_angular_radius(1.6);
    let _ = renderer.set_ray_traced_skylight_samples(2);
    let _ = renderer.set_ray_traced_reflections(1);
    let _ = renderer.set_ray_traced_gi(true);
    renderer.set_half_res_rt_gi(true);
    renderer.set_rt_denoise(0.84);
    Ok((asm.instances, vr_weapon, tris))
}

fn configure_golden_hour(renderer: &mut Renderer, wetness: f32, time_s: f32) {
    renderer.set_weather_params(time_s, wetness, 0.0, 0.5);
    renderer.set_ibl_intensity(1.08);
    // Dramatic golden-hour sun pouring diagonally through Sponza's open upper sky atrium onto the courtyard!
    renderer.set_light(Light {
        direction: [-0.28, 0.70, -0.65],
        color: [1.0, 0.88, 0.66],
        intensity: 8.4,
    });
    renderer.set_point_lights(&[
        PointLight::point([-1.8, 0.55, 1.25], [1.0, 0.46, 0.14], 18.0, 9.5, true),
        PointLight::point([1.6, 1.75, -1.45], [1.0, 0.66, 0.30], 14.0, 8.5, true),
        // High overhead open-atrium sky bounce (y=3.8m, outside near-lens fog cone) illuminating foreground gear & rifles
        PointLight::point([-4.8, 3.80, 0.05], [0.88, 0.92, 1.0], 18.0, 12.0, false),
    ]);
    renderer.set_volumetric_rt_config(VolumetricRtConfig {
        enabled: true,
        density: 0.020,
        scattering: 1.0,
        anisotropy_g: 0.84,
        height_falloff: 0.14,
        max_distance_m: 34.0,
        steps: 24,
        sun_boost: 3.4,
        point_light_boost: 0.55,
        fog_color: [1.0, 0.90, 0.76],
    });
    renderer.set_cinema_post_config(CinemaPostConfig {
        enabled: true,
        bloom_intensity: 0.26,
        bloom_threshold: 1.15,
        anamorphic_intensity: 0.13,
        agx_punch: 1.05,
        clarity_strength: 0.26,
        chromatic_dispersion: 0.0004,
        film_grain: 0.006,
        vignette_strength: 0.18,
        exposure: 1.25,
        ..Default::default()
    });
    renderer.set_particles(&[]);
    renderer.set_particle_streaks(&[]);
}

fn configure_storm_cinema(renderer: &mut Renderer, time_s: f32) {
    renderer.set_weather_params(time_s, 0.94, 0.0, 0.95);
    renderer.set_ibl_intensity(0.92);
    renderer.set_light(Light {
        direction: [-0.28, 0.78, -0.56],
        color: [0.76, 0.86, 1.0],
        intensity: 4.5,
    });
    renderer.set_point_lights(&[
        PointLight::point([-1.8, 0.55, 1.25], [1.0, 0.48, 0.14], 20.0, 10.0, true),
        PointLight::point([1.6, 1.75, -1.45], [1.0, 0.64, 0.28], 16.0, 9.0, true),
        PointLight::point([3.3, 1.35, 0.45], [1.0, 0.58, 0.18], 36.0, 12.5, true),
        // High overhead cool storm-sky bounce illuminating foreground rain-slicked soldiers & weapons
        PointLight::point([-4.6, 3.80, -0.15], [0.72, 0.86, 1.0], 18.0, 12.0, false),
    ]);
    renderer.set_rtao_config(RtaoConfig {
        enabled: true,
        radius_m: 0.85,
        rays_per_pixel: 8,
        intensity: 1.10,
        bias_m: 0.012,
    });
    renderer.set_volumetric_rt_config(VolumetricRtConfig {
        enabled: true,
        density: 0.022,
        scattering: 1.0,
        anisotropy_g: 0.76,
        height_falloff: 0.14,
        max_distance_m: 32.0,
        steps: 24,
        sun_boost: 1.8,
        point_light_boost: 0.85,
        fog_color: [0.82, 0.88, 0.98],
    });
    renderer.set_cinema_post_config(CinemaPostConfig {
        enabled: true,
        bloom_intensity: 0.30,
        bloom_threshold: 1.08,
        anamorphic_intensity: 0.18,
        agx_punch: 1.05,
        clarity_strength: 0.26,
        chromatic_dispersion: 0.00045,
        film_grain: 0.008,
        vignette_strength: 0.20,
        exposure: 1.24,
        ..Default::default()
    });

    let mut particles = Vec::with_capacity(64);
    for i in 0..40u32 {
        let phase = (time_s * 0.6 + i as f32 * 0.37).fract();
        let ang = i as f32 * 2.399 + time_s * 1.4;
        let rad = 0.08 + phase * 0.24;
        let fade = (1.0 - phase) * (phase * 6.0).min(1.0);
        particles.push(ParticleGpu {
            pos_size: [-1.8 + ang.cos() * rad, 0.16 + phase * 1.4, 1.25 + ang.sin() * rad, 0.012],
            color_alpha: [20.0 * fade, 6.2 * fade, 0.8 * fade, 0.92 * fade],
        });
    }
    renderer.set_particles(&particles);

    let mut streaks = Vec::with_capacity(380);
    streaks.push(ParticleStreakGpu {
        start_width: [1.0, 1.40, 0.22, 0.014],
        end_sharpness: [3.2, 1.36, 0.44, 2.8],
        color_alpha: [42.0, 16.0, 2.8, 0.98],
    });
    streaks.push(ParticleStreakGpu {
        start_width: [-0.8, 1.34, -0.30, 0.013],
        end_sharpness: [-2.6, 1.28, -0.56, 2.8],
        color_alpha: [38.0, 14.0, 2.4, 0.95],
    });
    let fall_dir = Vec3::new(0.18, -1.0, 0.10).normalize();
    for i in 0..340u32 {
        let h1 = i.wrapping_mul(2654435761) ^ 0x517CC1B7;
        let h2 = h1.wrapping_mul(2246822519);
        let h3 = h2.wrapping_mul(3266489917);
        let rx = ((h1 & 0xFFFF) as f32 / 65535.0) * 16.0 - 8.0;
        let rz = ((h2 & 0xFFFF) as f32 / 65535.0) * 4.4 - 2.2;
        let ry = ((h3 & 0xFFFF) as f32 / 65535.0) * 9.0 + 0.2;
        let head = Vec3::new(rx, ry, rz);
        let tail = head - fall_dir * 0.34;
        streaks.push(ParticleStreakGpu {
            start_width: [head.x, head.y, head.z, 0.0028],
            end_sharpness: [tail.x, tail.y, tail.z, 1.8],
            color_alpha: [0.64, 0.84, 1.18, 0.44],
        });
    }
    renderer.set_particle_streaks(&streaks);
}

fn run_capture_ultra(out_dir: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(out_dir)?;
    let assets = load_assets()?;

    let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))?;
    let info = adapter.get_info();

    // =========================================================================
    // 1. Native 4K 128-SPP 4-Bounce Hardware Path-Traced Close-Up Squad Portrait
    //    (Sunlit Open Courtyard + Real Multi-Bounce Radiosity + Volumetric Sunbeams + AgX!)
    // =========================================================================
    let p1 = out_dir.join("01_ultra_pathtraced_soldiers_4k.png");
    let pt_portrait_ms: f64;
    {
        let mut r4k = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(3840, 2160, &adapter, true))?;
        let mut pasm = UltraSceneAssembler::new();
        let i_sp = pasm.add_images(&assets.sponza.images);
        let i_us = pasm.add_images(&assets.us_stand.images);
        let i_uk = pasm.add_images(&assets.us_kneel.images);
        let i_op = pasm.add_images(&assets.opfor_stand.images);
        let fab = Some(MaterialExtras::tactical_fabric());
        pasm.add_asset(&assets.sponza, i_sp, Mat4::IDENTITY, Vec3::ZERO, 0.0, &[], None);
        // Position all 3 real human soldiers in the sunlit center of the Sponza atrium,
        // angled gracefully toward the camera with sunlit golden arches & crimson drapes behind them!
        pasm.add_asset(&assets.us_stand, i_us, Mat4::IDENTITY, Vec3::new(0.45, 0.0, -0.78), -1.32, &[], fab);
        pasm.add_asset(&assets.us_kneel, i_uk, Mat4::IDENTITY, Vec3::new(-0.02, 0.0, 0.06), -1.52, &[], fab);
        pasm.add_asset(&assets.opfor_stand, i_op, Mat4::IDENTITY, Vec3::new(0.50, 0.0, 0.86), -1.76, &[], fab);
        pasm.upload(&mut r4k)?;

        r4k.set_hdr_environment(Some(HdrEnvironment {
            width: assets.hdr.0,
            height: assets.hdr.1,
            rgb: &assets.hdr.2,
        }))?;
        r4k.set_clear(ClearColor { r: 0.0, g: 0.0, b: 0.0, a: 1.0 });
        r4k.set_tone_map(ToneMap::AgX);
        let _ = r4k.set_sun_angular_radius(2.2);
        r4k.set_ibl_intensity(1.15);
        r4k.set_weather_params(0.0, 0.15, 0.0, 0.0);
        // Steep golden sunlight pouring straight through Sponza's open sky atrium onto the soldiers
        r4k.set_light(Light {
            direction: [-0.45, 0.82, -0.35],
            color: [1.0, 0.91, 0.74],
            intensity: 9.0,
        });
        r4k.set_point_lights(&[
            // Warm studio key light sculpting faces/MultiCam/rifles (near-lens fade keeps foreground veil-free!)
            PointLight::point([-2.3, 2.45, -1.15], [1.0, 0.94, 0.84], 15.0, 10.0, true),
            // Cool sky-bounce fill from right colonnade for 3-point cinema relief
            PointLight::point([-2.2, 2.10,  1.25], [0.78, 0.88, 1.0], 9.0, 10.0, true),
            // Distant warm archway lantern behind the squad for subtle golden depth rim
            PointLight::point([6.5, 2.40, 0.00], [1.0, 0.74, 0.42], 16.0, 13.0, true),
        ]);
        r4k.set_path_tracer_config(PathTracerConfig {
            enabled: true,
            max_bounces: 4,
            samples_per_frame: 2,
            firefly_clamp: 16.0,
            sky_bounce_boost: 1.25,
            ..Default::default()
        });
        r4k.set_volumetric_rt_config(VolumetricRtConfig {
            enabled: true,
            density: 0.014,
            scattering: 1.0,
            anisotropy_g: 0.82,
            height_falloff: 0.10,
            max_distance_m: 28.0,
            steps: 24,
            sun_boost: 2.8,
            point_light_boost: 0.28,
            fog_color: [1.0, 0.92, 0.80],
        });
        r4k.set_cinema_post_config(CinemaPostConfig {
            enabled: true,
            bloom_intensity: 0.24,
            bloom_threshold: 1.20,
            anamorphic_intensity: 0.10,
            agx_punch: 1.04,
            clarity_strength: 0.28,
            chromatic_dispersion: 0.00035,
            film_grain: 0.005,
            vignette_strength: 0.16,
            exposure: 1.28,
            ..Default::default()
        });

        let cam_p = Camera {
            eye: [-2.65, 1.34, 0.04],
            target: [0.35, 1.12, 0.04],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 44.0,
            znear: 0.1,
            zfar: 120.0,
        };
        r4k.set_temporal_scene(cam_p, &pasm.instances)?;
        let t0 = Instant::now();
        // 64 frames x 2 spp = 128 SPP full 4-bounce Hardware Path Tracing at Native 4K!
        for f in 0..64u32 {
            r4k.frame();
            if f % 4 == 3 {
                if let Some((dev, _)) = r4k.device_queue() {
                    let _ = dev.poll(wgpu::PollType::wait_indefinitely());
                }
            }
        }
        if let Some((dev, _)) = r4k.device_queue() {
            let _ = dev.poll(wgpu::PollType::wait_indefinitely());
        }
        pt_portrait_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let px = pollster::block_on(r4k.capture_rgba())?;
        if mean_luma(&px) < 12.0 {
            return Err("01_ultra_pathtraced_soldiers_4k rendered too dark".into());
        }
        save_png(&p1, 3840, 2160, &px)?;
    }

    // =========================================================================
    // 2 & 3. Full Combat World at Native 4K (3840x2160):
    //    - 02: 128-SPP 4-Bounce Path-Traced + Volumetric Golden-Hour God-Rays Courtyard
    //    - 03: Real-Time Ultra Cinema Thunderstorm Combat + Measured DX12 FPS!
    // =========================================================================
    let p2 = out_dir.join("02_ultra_godrays_courtyard_4k.png");
    let p3 = out_dir.join("03_ultra_storm_combat_cinema_4k.png");
    let total_tris: usize;
    let rt_ultra_4k_ms: f64;
    let rt_ultra_67pct_ms: f64;
    {
        let mut r4k = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(3840, 2160, &adapter, true))?;
        let (instances, _, tris) = build_combat_world(&mut r4k, &assets, false)?;
        total_tris = tris;

        // Capture 02: 128-SPP 4-Bounce Hardware Path-Traced + Shadowed Volumetric Sunbeams Courtyard
        configure_golden_hour(&mut r4k, 0.58, 1.5);
        r4k.set_rtao_config(RtaoConfig { enabled: false, ..RtaoConfig::default() });
        r4k.set_path_tracer_config(PathTracerConfig {
            enabled: true,
            max_bounces: 4,
            samples_per_frame: 2,
            firefly_clamp: 16.0,
            sky_bounce_boost: 1.10,
            ..Default::default()
        });
        let cam_courtyard = Camera {
            eye: [-6.8, 1.85, 0.42],
            target: [2.2, 1.35, -0.25],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 180.0,
        };
        r4k.set_temporal_scene(cam_courtyard, &instances)?;
        for f in 0..64u32 {
            r4k.frame();
            if f % 4 == 3 {
                if let Some((dev, _)) = r4k.device_queue() {
                    let _ = dev.poll(wgpu::PollType::wait_indefinitely());
                }
            }
        }
        if let Some((dev, _)) = r4k.device_queue() {
            let _ = dev.poll(wgpu::PollType::wait_indefinitely());
        }
        let px2 = pollster::block_on(r4k.capture_rgba())?;
        if mean_luma(&px2) < 12.0 {
            return Err("02_ultra_godrays_courtyard_4k rendered too dark".into());
        }
        save_png(&p2, 3840, 2160, &px2)?;

        // Capture 03: Real-Time Ultra Cinema Thunderstorm Combat (Half-Res GI + 8-Ray RTAO + Volumetric RT + 5-Mip Bloom + AgX)
        r4k.set_path_tracer_config(PathTracerConfig { enabled: false, ..PathTracerConfig::default() });
        configure_storm_cinema(&mut r4k, 2.2);
        let cam_storm = Camera {
            eye: [-5.35, 1.58, 0.02],
            target: [2.8, 1.32, -0.20],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 52.0,
            znear: 0.1,
            zfar: 180.0,
        };
        r4k.reset_temporal_history();
        r4k.set_temporal_scene(cam_storm, &instances)?;
        for _ in 0..24 {
            r4k.frame();
        }
        if let Some((dev, _)) = r4k.device_queue() {
            let _ = dev.poll(wgpu::PollType::wait_indefinitely());
        }
        let px3 = pollster::block_on(r4k.capture_rgba())?;
        if mean_luma(&px3) < 10.0 {
            return Err("03_ultra_storm_combat_cinema_4k rendered too dark".into());
        }
        save_png(&p3, 3840, 2160, &px3)?;

        // Measure Native 4K (100%) Real-Time Ultra Cinema GPU frame time
        let mut s4k = Vec::with_capacity(16);
        for _ in 0..16 {
            let t0 = Instant::now();
            r4k.frame();
            if let Some((dev, _)) = r4k.device_queue() {
                let _ = dev.poll(wgpu::PollType::wait_indefinitely());
            }
            s4k.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        s4k.sort_by(f64::total_cmp);
        rt_ultra_4k_ms = s4k[s4k.len() / 2];

        // Measure 4K AetherSR Cinema Quality (67%) Real-Time Ultra Cinema GPU frame time
        let _ = r4k.set_render_scale(0.67);
        for _ in 0..6 {
            r4k.frame();
            if let Some((dev, _)) = r4k.device_queue() {
                let _ = dev.poll(wgpu::PollType::wait_indefinitely());
            }
        }
        let mut s67 = Vec::with_capacity(16);
        for _ in 0..16 {
            let t0 = Instant::now();
            r4k.frame();
            if let Some((dev, _)) = r4k.device_queue() {
                let _ = dev.poll(wgpu::PollType::wait_indefinitely());
            }
            s67.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        s67.sort_by(f64::total_cmp);
        rt_ultra_67pct_ms = s67[s67.len() / 2];
    }

    // =========================================================================
    // 4. 3840x1920 Hyper-Real VR Stereo Side-by-Side (Ultra Cinema + Volumetric God-Rays + RTAO + AgX!)
    // =========================================================================
    let p4 = out_dir.join("04_ultra_vr_cinema_sbs_4k.png");
    {
        let (ew, eh) = (1920u32, 1920u32);
        let mut rvr = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(ew, eh, &adapter, true))?;
        let (mut instances, vr_weapon, _) = build_combat_world(&mut rvr, &assets, true)?;
        configure_golden_hour(&mut rvr, 0.48, 1.8);
        rvr.set_rt_denoise(0.92);
        rvr.set_rtao_config(RtaoConfig {
            enabled: true,
            radius_m: 0.85,
            rays_per_pixel: 8,
            intensity: 1.05,
            bias_m: 0.012,
        });

        let mut vr = VrSession::new(VrHeadsetPreset::PcvrUltra);
        vr.head_pose = VrPose6D {
            position: Vec3::new(-5.5, 1.52, -0.05),
            orientation: Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2).normalize(),
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
        };
        vr.left_controller.grip = 1.0;
        vr.right_controller.grip = 1.0;
        vr.step(1.0 / 90.0, 0.0, 0.0);

        // Place player two-handed AKM in VR right-hand space
        if let Some(wr) = vr_weapon {
            let head_pos = vr.predicted_head_pose.position;
            let head_rot = vr.predicted_head_pose.orientation;
            let fwd = (head_rot * Vec3::NEG_Z).normalize();
            let right = (head_rot * Vec3::X).normalize();
            let up = (head_rot * Vec3::Y).normalize();
            let gun_pos = head_pos + fwd * 0.44 + right * 0.16 - up * 0.19;
            let yaw = fwd.x.atan2(fwd.z);
            for idx in wr {
                instances[idx].mesh.position = gun_pos.to_array();
                instances[idx].mesh.yaw = yaw;
            }
        }

        let cam_dummy = Camera {
            eye: vr.predicted_head_pose.position.to_array(),
            target: (vr.predicted_head_pose.position + vr.predicted_head_pose.orientation * Vec3::NEG_Z * 8.0).to_array(),
            up: [0.0, 1.0, 0.0],
            fovy_deg: 95.0,
            znear: 0.05,
            zfar: 180.0,
        };
        rvr.set_vr_eye_view_proj(vr.left_eye.view_proj(0.05, 180.0), vr.left_eye.position.to_array());
        rvr.reset_temporal_history();
        for _ in 0..20 {
            rvr.set_temporal_scene(cam_dummy, &instances)?;
            rvr.frame();
        }
        let left_rgba = pollster::block_on(rvr.capture_rgba())?;

        rvr.set_vr_eye_view_proj(vr.right_eye.view_proj(0.05, 180.0), vr.right_eye.position.to_array());
        rvr.reset_temporal_history();
        for _ in 0..20 {
            rvr.set_temporal_scene(cam_dummy, &instances)?;
            rvr.frame();
        }
        let right_rgba = pollster::block_on(rvr.capture_rgba())?;

        let (dev, queue) = rvr.device_queue().expect("device");
        let comp = VrStereoCompositor::new(dev, ew, eh, VrOutputMode::SideBySide);
        let sbs = comp.composite_rgba(
            dev,
            queue,
            &left_rgba,
            &right_rgba,
            &VrOpticsConfig { output_mode: VrOutputMode::SideBySide, ..VrOpticsConfig::default() },
        )?;
        let (sw, sh) = comp.output_size();
        if mean_luma(&sbs) < 12.0 {
            return Err("04_ultra_vr_cinema_sbs_4k rendered too dark".into());
        }
        save_png(&p4, sw, sh, &sbs)?;
    }

    println!(
        "{}",
        json!({
            "adapter": info.name,
            "backend": format!("{:?}", info.backend),
            "total_triangles": total_tris,
            "pathtracer_4k_128spp_total_ms": pt_portrait_ms,
            "pathtracer_4k_ms_per_2spp_frame": pt_portrait_ms / 64.0,
            "realtime_ultra_4k_native_p50_ms": rt_ultra_4k_ms,
            "realtime_ultra_4k_native_fps": 1000.0 / rt_ultra_4k_ms.max(0.01),
            "realtime_ultra_4k_aethersr_67pct_p50_ms": rt_ultra_67pct_ms,
            "realtime_ultra_4k_aethersr_67pct_fps": 1000.0 / rt_ultra_67pct_ms.max(0.01),
            "captures": [p1, p2, p3, p4],
        })
    );
    Ok(())
}

#[cfg(windows)]
mod win_ultra_live {
    use super::*;
    use std::num::NonZeroIsize;
    use wgpu::rwh::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
    use windows::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRect, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetClientRect, GetForegroundWindow, PeekMessageW, PostQuitMessage, RegisterClassW,
        SetForegroundWindow, ShowWindow, TranslateMessage, CW_USEDEFAULT, MSG, PM_REMOVE, SW_SHOW,
        WM_CLOSE, WM_QUIT, WNDCLASSW, WS_OVERLAPPEDWINDOW,
    };

    struct Win(HWND, HINSTANCE);
    impl Win {
        fn open(extent: [u32; 2], title: PCWSTR) -> Result<Self, Box<dyn Error>> {
            let hinst: HINSTANCE = unsafe { GetModuleHandleW(None)? }.into();
            let class = w!("AetherUltraCinemaWindow");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst,
                lpszClassName: class,
                ..Default::default()
            };
            unsafe { RegisterClassW(&wc) };
            let mut r = RECT { left: 0, top: 0, right: extent[0] as i32, bottom: extent[1] as i32 };
            unsafe { AdjustWindowRect(&mut r, WS_OVERLAPPEDWINDOW, false)? };
            let hwnd = unsafe {
                CreateWindowExW(
                    Default::default(), class, title, WS_OVERLAPPEDWINDOW,
                    CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top,
                    None, None, Some(hinst), None,
                )?
            };
            Ok(Self(hwnd, hinst))
        }
        fn size(&self) -> Result<(u32, u32), Box<dyn Error>> {
            let mut r = RECT::default();
            unsafe { GetClientRect(self.0, &mut r)? };
            Ok(((r.right - r.left).max(1) as u32, (r.bottom - r.top).max(1) as u32))
        }
        fn show(&self) {
            unsafe { let _ = ShowWindow(self.0, SW_SHOW); let _ = SetForegroundWindow(self.0); }
        }
        fn key_down(&self, vk: i32) -> bool {
            unsafe { GetForegroundWindow() == self.0 && GetAsyncKeyState(vk) < 0 }
        }
        fn surface<'a>(&'a self, inst: &wgpu::Instance) -> Result<wgpu::Surface<'a>, wgpu::CreateSurfaceError> {
            let mut h = Win32WindowHandle::new(NonZeroIsize::new(self.0 .0 as isize).unwrap());
            h.hinstance = NonZeroIsize::new(self.1 .0 as isize);
            unsafe {
                inst.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_window_handle: RawWindowHandle::Win32(h),
                    raw_display_handle: Some(RawDisplayHandle::Windows(WindowsDisplayHandle::new())),
                })
            }
        }
    }
    impl Drop for Win {
        fn drop(&mut self) { unsafe { let _ = DestroyWindow(self.0); } }
    }
    unsafe extern "system" fn wnd_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m == WM_CLOSE { unsafe { PostQuitMessage(0) }; return LRESULT(0); }
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    fn pump_quit() -> bool {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT { return true; }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        false
    }

    pub fn run_live() -> Result<(), Box<dyn Error>> {
        let assets = load_assets()?;
        let win = Win::open(
            [1600, 900],
            w!("Aether Engine | Ultra-Photoreal Cinema & DXR 1.1 Path Tracer — P: Path Tracer | G: God-Rays | O: RTAO | V: Weather | WASD+Arrows | ESC: Quit"),
        )?;
        let (w, h) = win.size()?;
        let inst = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
        let surf_raw = win.surface(&inst)?;
        let mut surf = pollster::block_on(SurfaceRenderer::open_pbr_taa(&inst, surf_raw, w, h, true))?;
        let (instances, _, _) = build_combat_world(surf.renderer_mut(), &assets, false)?;
        let mut pt_on = false;
        let mut godrays_on = true;
        let mut rtao_on = true;
        let mut weather = 0u8;
        let mut eye = Vec3::new(-6.2, 1.75, 0.35);
        let mut yaw = 1.50f32;
        let mut pitch = -0.05f32;
        let mut time_s = 1.5f32;
        let (mut prev_p, mut prev_g, mut prev_o, mut prev_v) = (false, false, false, false);
        let mut last = Instant::now();
        win.show();

        loop {
            if pump_quit() || win.key_down(i32::from(VK_ESCAPE.0)) { break; }
            let now = Instant::now();
            let dt = now.duration_since(last).as_secs_f32().clamp(0.001, 0.05);
            last = now;
            time_s += dt;

            let p_dn = win.key_down(i32::from(b'P'));
            if p_dn && !prev_p { pt_on = !pt_on; }
            prev_p = p_dn;

            let g_dn = win.key_down(i32::from(b'G'));
            if g_dn && !prev_g { godrays_on = !godrays_on; }
            prev_g = g_dn;

            let o_dn = win.key_down(i32::from(b'O'));
            if o_dn && !prev_o { rtao_on = !rtao_on; }
            prev_o = o_dn;

            let v_dn = win.key_down(i32::from(b'V'));
            if v_dn && !prev_v { weather = (weather + 1) % 2; }
            prev_v = v_dn;

            if win.key_down(0x25) { yaw -= 1.6 * dt; }
            if win.key_down(0x27) { yaw += 1.6 * dt; }
            if win.key_down(0x26) { pitch = (pitch + 1.1 * dt).clamp(-0.6, 0.6); }
            if win.key_down(0x28) { pitch = (pitch - 1.1 * dt).clamp(-0.6, 0.6); }
            let fwd = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), -yaw.cos() * pitch.cos()).normalize();
            let right = fwd.cross(Vec3::Y).normalize();
            if win.key_down(i32::from(b'W')) { eye += Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero() * (3.2 * dt); }
            if win.key_down(i32::from(b'S')) { eye -= Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero() * (3.2 * dt); }
            if win.key_down(i32::from(b'D')) { eye += right * (3.2 * dt); }
            if win.key_down(i32::from(b'A')) { eye -= right * (3.2 * dt); }
            eye.x = eye.x.clamp(-10.0, 10.0);
            eye.z = eye.z.clamp(-2.2, 2.2);

            let r = surf.renderer_mut();
            if weather == 0 {
                configure_golden_hour(r, 0.58, time_s);
            } else {
                configure_storm_cinema(r, time_s);
            }
            r.set_path_tracer_config(PathTracerConfig {
                enabled: pt_on,
                max_bounces: 4,
                samples_per_frame: 1,
                firefly_clamp: 14.0,
                sky_bounce_boost: 1.1,
                ..Default::default()
            });
            r.set_rtao_config(RtaoConfig { enabled: rtao_on && !pt_on, ..RtaoConfig::default() });
            if !godrays_on {
                r.set_volumetric_rt_config(VolumetricRtConfig { enabled: false, ..VolumetricRtConfig::default() });
            }

            let cam = Camera {
                eye: eye.to_array(),
                target: (eye + fwd * 8.0).to_array(),
                up: [0.0, 1.0, 0.0],
                fovy_deg: 50.0,
                znear: 0.1,
                zfar: 180.0,
            };
            surf.set_temporal_scene(cam, &instances)?;
            if !surf.present()? {
                std::thread::sleep(Duration::from_millis(8));
            }
        }
        surf.wait_idle(Duration::from_secs(3))?;
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--capture-ultra") {
        let dir = std::env::var_os("AETHER_EVIDENCE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/evidence")
            })
            .join("ultra-cinema");
        run_capture_ultra(&dir)
    } else {
        #[cfg(windows)]
        {
            win_ultra_live::run_live()
        }
        #[cfg(not(windows))]
        {
            Err("Live cinema window requires Windows; pass --capture-ultra".into())
        }
    }
}
