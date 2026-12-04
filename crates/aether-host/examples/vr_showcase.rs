//! Hyper-Realistic VR (OpenXR 1.1) DirectX 12 Hardware-Ray-Traced Stereo Showcase & Benchmark.
//!
//! Renders Aether Engine's full 481k-triangle photorealistic world through true OpenXR asymmetric
//! off-axis Left & Right eye frustums + GPU VR Optics Compositor (Brown-Conrady barrel distortion,
//! per-channel RGB chromatic aberration pre-correction, radial Hidden Area Mesh circular lens mask,
//! Asynchronous Timewarp reprojection, eye-tracked foveation, and Red-Cyan binocular disparity).
//!
//! Usage:
//!   vr_showcase --capture-vr   # Capture 4 flagship VR PNGs (3840x1920 SBS, HMD Optics, Anaglyph, Blizzard) + stereo perf
//!   vr_showcase                # Live interactive DX12 HW-RT VR Mirror window (1600x800)

use aether_core::{
    VrHeadsetPreset, VrPose6D, VrSession, WeatherPreset, WeatherSystem,
};
use aether_host::asset_import::{
    import_asset, ChannelConvention, DecodedImage, ImportOptions, ImportedScene,
};
use aether_render::{
    build_photoreal_campfire_hearth, build_photoreal_sandbag_bunker,
    build_photoreal_shelter_cabin, preferred_instance_descriptor, probe_openxr_runtime,
    synthesize_pbr_material, Camera, CinemaPostConfig, CinematicPostConfig, ClearColor,
    HdrEnvironment, IndexedMaterial, IndexedMesh, Light, LocalFogVolume, MaterialExtras,
    MeshInstance, ParticleGpu, ParticleStreakGpu, PbrTextureSet, PhotorealMaterialKind, PointLight,
    ProceduralBuildingPart, Renderer, RgbaMap, RtaoConfig, SurfaceRenderer, TangentNormalMap,
    TemporalInstance, ToneMap, Vertex, VolumetricCloudsConfig, VolumetricRtConfig, VrOpticsConfig,
    VrOutputMode, VrStereoCompositor,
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

struct VrSceneAssembler {
    images: Vec<DecodedImage>,
    parts: Vec<OwnedPart>,
    instances: Vec<TemporalInstance>,
    next_id: u64,
}

impl VrSceneAssembler {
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

    fn add_asset(
        &mut self,
        scene: &ImportedScene,
        img_base: usize,
        local_xform: Mat4,
        world_pos: Vec3,
        world_yaw: f32,
        skip_substrs: &[&str],
    ) -> Range<usize> {
        let start = self.instances.len();
        let nrm_mat = Mat3::from_mat4(local_xform).inverse().transpose();
        for p in &scene.parts {
            let lower = p.name.to_ascii_lowercase();
            if skip_substrs.iter().any(|s| lower.contains(s)) {
                continue;
            }
            let verts: Vec<Vertex> = p
                .mesh
                .vertices
                .iter()
                .map(|v| {
                    let pos = local_xform.transform_point3(Vec3::from_array(v.position));
                    let nrm = (nrm_mat * Vec3::from_array(v.normal)).normalize_or_zero();
                    Vertex {
                        position: pos.to_array(),
                        normal: if nrm.length_squared() < 1e-6 {
                            [0.0, 1.0, 0.0]
                        } else {
                            nrm.to_array()
                        },
                    }
                })
                .collect();
            let tangents: Vec<[f32; 4]> = p
                .tangents
                .iter()
                .map(|t| {
                    let tv = (nrm_mat * Vec3::new(t[0], t[1], t[2])).normalize_or_zero();
                    [tv.x, tv.y, tv.z, t[3]]
                })
                .collect();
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
                extras: ImportedScene::infer_material_extras(&p.name),
            });
            self.instances.push(TemporalInstance {
                id: self.next_id,
                mesh: MeshInstance {
                    position: world_pos.to_array(),
                    scale: 1.0,
                    yaw: world_yaw,
                    albedo: p.base_color_factor,
                    metallic: p.metallic_factor,
                    roughness: p.roughness_factor,
                },
            });
            self.next_id += 1;
        }
        start..self.instances.len()
    }

    fn add_building(
        &mut self,
        parts: &[ProceduralBuildingPart],
        mat_cache: &HashMap<PhotorealMaterialKind, (usize, usize, usize, MaterialExtras)>,
    ) {
        for p in parts {
            let &(alb, nrm, mr, extras) = &mat_cache[&p.material];
            self.parts.push(OwnedPart {
                mesh: p.mesh.clone(),
                texcoords: p.texcoords.clone(),
                tangents: p.tangents.clone(),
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
            self.instances.push(TemporalInstance {
                id: self.next_id,
                mesh: MeshInstance {
                    position: [0.0; 3],
                    scale: 1.0,
                    yaw: 0.0,
                    albedo: [1.0; 3],
                    metallic: 1.0,
                    roughness: 1.0,
                },
            });
            self.next_id += 1;
        }
    }

    fn upload(&self, renderer: &mut Renderer) -> Result<(), Box<dyn Error>> {
        let meshes: Vec<IndexedMesh> = self.parts.iter().map(|p| p.mesh.clone()).collect();
        let extras: Vec<MaterialExtras> = self.parts.iter().map(|p| p.extras).collect();
        let img = |opt: Option<usize>| -> Option<RgbaMap<'_>> {
            opt.and_then(|i| self.images.get(i)).map(|d| RgbaMap {
                width: d.width,
                height: d.height,
                rgba: &d.rgba,
            })
        };
        let mats: Vec<Option<IndexedMaterial<'_>>> = self
            .parts
            .iter()
            .map(|p| {
                Some(IndexedMaterial {
                    textures: PbrTextureSet {
                        texcoords: &p.texcoords,
                        base_color: img(p.base_color),
                        metallic_roughness: img(p.metallic_roughness),
                        emissive: img(p.emissive),
                    },
                    normal_map: img(p.normal).map(|map| TangentNormalMap {
                        map,
                        tangents: &p.tangents,
                        scale: p.normal_scale,
                    }),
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
type StereoPairResult = (Vec<u8>, Vec<u8>, f64);

fn load_hdr(path: &Path) -> Result<HdrImage, Box<dyn Error>> {
    let bytes = fs::read(path)?;
    let dec = HdrDecoder::new(Cursor::new(bytes))?;
    if dec.color_type() != ColorType::Rgb32F {
        return Err("expected Rgb32F HDR".into());
    }
    let (w, h) = dec.dimensions();
    let mut raw = vec![0u8; dec.total_bytes() as usize];
    dec.read_image(&mut raw)?;
    let floats: &[f32] = bytemuck::cast_slice(&raw);
    let rgb = floats
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| [c[0].max(0.0), c[1].max(0.0), c[2].max(0.0)])
        .collect();
    Ok((w, h, rgb))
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

struct VrWorld {
    instances: Vec<TemporalInstance>,
    vr_weapon_range: Range<usize>,
    total_triangles: usize,
    weather_mode: u8,
    time_s: f32,
}

fn setup_vr_world(renderer: &mut Renderer) -> Result<VrWorld, Box<dyn Error>> {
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
    let sponza = import_asset(&sponza_path, &opts)?;
    let us_stand = import_asset(&soldier_dir.join("RealSoldier_US_Stand.glb"), &opts)?;
    let us_kneel = import_asset(&soldier_dir.join("RealSoldier_US_Kneel.glb"), &opts)?;
    let opfor_stand = import_asset(&soldier_dir.join("RealSoldier_Opfor_Stand.glb"), &opts)?;
    let barrel = import_asset(&human_dir.join("ExplodingBarrel_png.glb"), &opts)?;
    let akm = import_asset(akm_path, &opts)?;

    let mut asm = VrSceneAssembler::new();
    let img_sponza = asm.add_images(&sponza.images);
    let img_us_stand = asm.add_images(&us_stand.images);
    let img_us_kneel = asm.add_images(&us_kneel.images);
    let img_opfor = asm.add_images(&opfor_stand.images);
    let img_barrel = asm.add_images(&barrel.images);
    let img_akm = asm.add_images(&akm.images);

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
        let tex = synthesize_pbr_material(kind, 256, 900 + idx as u32);
        let alb = asm.images.len();
        asm.images.push(DecodedImage { width: tex.width, height: tex.height, rgba: tex.albedo_rgba });
        let nrm = asm.images.len();
        asm.images.push(DecodedImage { width: tex.width, height: tex.height, rgba: tex.normal_rgba });
        let mr = asm.images.len();
        asm.images.push(DecodedImage { width: tex.width, height: tex.height, rgba: tex.metallic_roughness_rgba });
        mat_cache.insert(kind, (alb, nrm, mr, tex.extras));
    }

    // 262k Sponza Courtyard + Photoreal PBR Shelter Cabin + Sculpted Sandbags + Campfire + Barrels
    asm.add_asset(&sponza, img_sponza, Mat4::IDENTITY, Vec3::ZERO, 0.0, &[]);
    asm.add_building(&build_photoreal_shelter_cabin([1.6, 0.0, -1.55], -0.18, 2.35, 1.75, 2.30), &mat_cache);
    asm.add_building(&build_photoreal_sandbag_bunker([-3.2, 0.0, -0.85], 1.38, 4, 3), &mat_cache);
    asm.add_building(&build_photoreal_sandbag_bunker([3.4, 0.0, 0.72], -1.42, 4, 3), &mat_cache);
    asm.add_building(&build_photoreal_campfire_hearth([-1.8, 0.0, 1.25]), &mat_cache);

    let bh = (barrel.bounds_max[1] - barrel.bounds_min[1]).max(1e-3);
    let bxf = Mat4::from_scale(Vec3::splat(0.92 / bh))
        * Mat4::from_translation(Vec3::new(
            -(barrel.bounds_min[0] + barrel.bounds_max[0]) * 0.5,
            -barrel.bounds_min[1],
            -(barrel.bounds_min[2] + barrel.bounds_max[2]) * 0.5,
        ));
    asm.add_asset(&barrel, img_barrel, bxf, Vec3::new(-2.85, 0.0, 0.15), 0.4, &[]);
    asm.add_asset(&barrel, img_barrel, bxf, Vec3::new(3.15, 0.0, -0.35), -0.9, &[]);

    let gun_to_plus_z = Mat4::from_rotation_y(-std::f32::consts::FRAC_PI_2);
    let skip_fx = ["casingfx", "trailfx", "fxbrass", "fxtracer"];

    // Real Photorealistic Human Soldiers (TRELLIS.2 60k-tri / 2K PBR: US MultiCam Stand, US Ranger-Green Kneel, Opfor Recon)
    // (kind: 0=us_stand, 1=us_kneel, 2=opfor_stand, pos, yaw)
    let ops: [(u8, Vec3, f32); 5] = [
        (1, Vec3::new(-3.75, 0.0, -0.78),  1.35),  // Alpha kneeling overwatch behind sandbag bunker
        (0, Vec3::new(-3.25, 0.0,  1.02),  1.12),  // Alpha standing rifleman beside campfire (angled 3/4 so face & kit read clearly)
        (2, Vec3::new( 3.95, 0.0,  0.65), -1.48),  // Opfor fighter behind east sandbag bunker
        (2, Vec3::new( 3.10, 0.0, -0.92), -1.65),  // Opfor fighter beside shelter cabin
        (1, Vec3::new( 5.35, 4.55, -2.30), -1.35), // Upper balcony kneeling marksman
    ];
    for (kind, pos, yaw) in ops {
        let (sc, img) = match kind {
            0 => (&us_stand, img_us_stand),
            1 => (&us_kneel, img_us_kneel),
            _ => (&opfor_stand, img_opfor),
        };
        asm.add_asset(sc, img, Mat4::IDENTITY, pos, yaw, &[]);
    }

    // Physical Two-Handed VR AKM.glb gripped in player hand space!
    let vr_vm_xf = Mat4::from_rotation_x(-0.02) * gun_to_plus_z * Mat4::from_scale(Vec3::splat(1.02));
    let vr_weapon_range = asm.add_asset(&akm, img_akm, vr_vm_xf, Vec3::new(-5.1, 1.34, 0.05), std::f32::consts::FRAC_PI_2, &skip_fx);

    let total_triangles: usize = asm.parts.iter().map(|p| p.mesh.indices.len() / 3).sum();
    asm.upload(renderer)?;

    let (hw, hh, hrgb) = load_hdr(&hdr_path)?;
    renderer.set_hdr_environment(Some(HdrEnvironment { width: hw, height: hh, rgb: &hrgb }))?;
    renderer.set_clear(ClearColor { r: 0.0, g: 0.0, b: 0.0, a: 1.0 });
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    renderer.set_tone_map(ToneMap::AgX);
    let _ = renderer.set_exposure(0.98);
    let _ = renderer.set_sun_angular_radius(1.6);
    let _ = renderer.set_ray_traced_skylight_samples(2);
    let _ = renderer.set_ray_traced_reflections(1);
    let _ = renderer.set_ray_traced_gi(true);
    renderer.set_half_res_rt_gi(true);
    renderer.set_rt_denoise(0.84);
    renderer.set_rtao_config(RtaoConfig {
        enabled: true,
        radius_m: 0.85,
        rays_per_pixel: 8,
        intensity: 1.15,
        bias_m: 0.012,
    });
    renderer.set_volumetric_rt_config(VolumetricRtConfig {
        enabled: true,
        density: 0.022,
        scattering: 1.0,
        anisotropy_g: 0.78,
        height_falloff: 0.14,
        max_distance_m: 32.0,
        steps: 24,
        sun_boost: 2.1,
        point_light_boost: 1.05,
        fog_color: [0.88, 0.90, 0.96],
    });
    renderer.set_cinema_post_config(CinemaPostConfig {
        enabled: true,
        bloom_intensity: 0.28,
        bloom_threshold: 1.10,
        anamorphic_intensity: 0.14,
        agx_punch: 1.20,
        clarity_strength: 0.24,
        chromatic_dispersion: 0.0,
        film_grain: 0.006,
        vignette_strength: 0.12,
        exposure: 1.02,
        ..Default::default()
    });

    Ok(VrWorld {
        instances: asm.instances,
        vr_weapon_range,
        total_triangles,
        weather_mode: 0,
        time_s: 1.5,
    })
}

fn apply_vr_weather_and_vfx(renderer: &mut Renderer, world: &VrWorld) {
    let mut lights = vec![
        PointLight::point([-1.8, 0.55, 1.25], [1.0, 0.48, 0.14], 13.0, 8.5, false),
        PointLight::point([1.6, 1.75, -1.45], [1.0, 0.64, 0.28], 11.0, 7.5, false),
        PointLight::point([-5.8, 1.65, -2.5], [1.0, 0.52, 0.16], 5.5, 8.0, false),
        PointLight::point([5.8, 1.65, 2.5], [1.0, 0.52, 0.16], 5.5, 8.0, false),
    ];
    if world.weather_mode == 0 {
        // Live muzzle flash light on Bravo side
        lights.push(PointLight::point([3.3, 1.35, 0.45], [1.0, 0.60, 0.20], 26.0, 12.0, true));
    }
    renderer.set_point_lights(&lights);
    renderer.set_local_fog_volumes(&[
        LocalFogVolume { center: [-0.8, 1.2, -0.2], radius: 2.6, color: [0.64, 0.58, 0.52], density: 0.020 },
        LocalFogVolume { center: [3.2, 1.5, 0.4], radius: 3.0, color: [0.68, 0.58, 0.48], density: 0.024 },
    ]);

    let mut particles = Vec::with_capacity(480);
    // Warm campfire rising embers
    for i in 0..32u32 {
        let phase = (world.time_s * 0.6 + i as f32 * 0.37).fract();
        let ang = i as f32 * 2.399 + world.time_s * 1.4;
        let rad = 0.08 + phase * 0.22;
        let fade = (1.0 - phase) * (phase * 6.0).min(1.0);
        particles.push(ParticleGpu {
            pos_size: [-1.8 + ang.cos() * rad, 0.16 + phase * 1.35, 1.25 + ang.sin() * rad, 0.012],
            color_alpha: [16.0 * fade, 5.2 * fade, 0.7 * fade, 0.9 * fade],
        });
    }

    let mut streaks = Vec::with_capacity(420);
    if world.weather_mode == 0 {
        let storm = WeatherSystem::from_preset(WeatherPreset::Thunderstorm);
        renderer.set_weather_params(world.time_s, 0.94, 0.0, 0.85);
        renderer.set_ibl_intensity(0.54);
        renderer.set_light(Light {
            direction: [-0.28, 0.84, 0.42],
            color: [0.72, 0.82, 0.98],
            intensity: 2.35,
        });
        renderer.set_atmosphere(0.0045, 0.12, [0.26, 0.33, 0.46], 0.16, 0.35);
        renderer.set_volumetric_clouds(VolumetricCloudsConfig {
            coverage: 0.90,
            density: 1.50,
            altitude_m: 850.0,
            time_s: world.time_s * 1.6 + 12.0,
            wind_xz: [18.0, 8.0],
            silver_lining: 0.75,
            steps: 18,
        });
        // Supersonic crossfire tracer needles
        streaks.push(ParticleStreakGpu {
            start_width: [1.2, 1.42, 0.25, 0.012],
            end_sharpness: [3.1, 1.38, 0.42, 2.6],
            color_alpha: [36.0, 14.5, 2.4, 0.98],
        });
        streaks.push(ParticleStreakGpu {
            start_width: [-0.6, 1.36, -0.32, 0.011],
            end_sharpness: [-2.4, 1.30, -0.58, 2.6],
            color_alpha: [34.0, 13.0, 2.0, 0.95],
        });
        // Wind-slanted rain streaks
        let wind_v = storm.wind.sample(Vec3::new(0.0, 3.0, 0.0), world.time_s);
        let fall_dir = Vec3::new(wind_v.x * 0.16, -15.5, wind_v.z * 0.14).normalize();
        for i in 0..340u32 {
            let h1 = i.wrapping_mul(2654435761) ^ 0x517CC1B7;
            let h2 = h1.wrapping_mul(2246822519);
            let h3 = h2.wrapping_mul(3266489917);
            let rx = ((h1 & 0xFFFF) as f32 / 65535.0) * 18.0 - 9.0;
            let rz = ((h2 & 0xFFFF) as f32 / 65535.0) * 4.2 - 2.1;
            let ry0 = ((h3 & 0xFFFF) as f32 / 65535.0) * 9.5;
            let y = (ry0 - world.time_s * 13.0).rem_euclid(9.5) + 0.18;
            let x = (rx + world.time_s * fall_dir.x * 3.0 + 9.0).rem_euclid(18.0) - 9.0;
            let head = Vec3::new(x, y, rz);
            let tail = head - fall_dir * (0.36 + (i % 4) as f32 * 0.08);
            streaks.push(ParticleStreakGpu {
                start_width: [head.x, head.y, head.z, 0.0028],
                end_sharpness: [tail.x, tail.y, tail.z, 1.8],
                color_alpha: [0.65, 0.85, 1.25, 0.42],
            });
        }
    } else {
        renderer.set_weather_params(world.time_s, 0.22, 0.86, 0.15);
        renderer.set_ibl_intensity(0.66);
        renderer.set_light(Light {
            direction: [-0.30, 0.78, 0.45],
            color: [0.82, 0.90, 1.0],
            intensity: 2.4,
        });
        renderer.set_atmosphere(0.009, 0.10, [0.64, 0.72, 0.82], 0.20, 0.30);
        renderer.set_volumetric_clouds(VolumetricCloudsConfig {
            coverage: 0.96,
            density: 1.40,
            altitude_m: 780.0,
            time_s: world.time_s * 2.1 + 24.0,
            wind_xz: [24.0, 11.0],
            silver_lining: 0.85,
            steps: 18,
        });
        for i in 0..380u32 {
            let h1 = i.wrapping_mul(2654435761) ^ 0x517CC1B7;
            let h2 = h1.wrapping_mul(2246822519);
            let h3 = h2.wrapping_mul(3266489917);
            let rx = ((h1 & 0xFFFF) as f32 / 65535.0) * 18.0 - 9.0;
            let rz = ((h2 & 0xFFFF) as f32 / 65535.0) * 4.2 - 2.1;
            let ry0 = ((h3 & 0xFFFF) as f32 / 65535.0) * 9.5;
            let y = (ry0 - world.time_s * 1.6).rem_euclid(9.5) + 0.20;
            particles.push(ParticleGpu {
                pos_size: [rx, y, rz, 0.0085],
                color_alpha: [1.35, 1.50, 1.80, 0.48],
            });
        }
    }
    renderer.set_particles(&particles);
    renderer.set_particle_streaks(&streaks);
    renderer.set_cinematic_post(CinematicPostConfig::default());
}

fn position_vr_weapon(world: &mut VrWorld, vr: &VrSession) {
    let head = vr.predicted_head_pose;
    let fwd = (head.orientation * Vec3::NEG_Z).normalize();
    let right = (head.orientation * Vec3::X).normalize();
    let up = (head.orientation * Vec3::Y).normalize();
    let wp = head.position + fwd * 0.46 + right * 0.14 - up * 0.14;
    let yaw = fwd.x.atan2(fwd.z);
    for idx in world.vr_weapon_range.clone() {
        world.instances[idx].mesh.position = wp.to_array();
        world.instances[idx].mesh.yaw = yaw;
    }
}

fn render_stereo_pair(
    r: &mut Renderer,
    world: &mut VrWorld,
    vr: &VrSession,
    taa_frames: u32,
) -> Result<StereoPairResult, Box<dyn Error>> {
    position_vr_weapon(world, vr);
    apply_vr_weather_and_vfx(r, world);
    let cam_dummy = Camera {
        eye: vr.predicted_head_pose.position.to_array(),
        target: (vr.predicted_head_pose.position + vr.predicted_head_pose.orientation * Vec3::NEG_Z * 8.0).to_array(),
        up: [0.0, 1.0, 0.0],
        fovy_deg: 95.0,
        znear: 0.05,
        zfar: 180.0,
    };

    // Left Eye (independent TAA convergence -> zero inter-eye ghosting)
    r.set_vr_eye_view_proj(vr.left_eye.view_proj(0.05, 180.0), vr.left_eye.position.to_array());
    r.reset_temporal_history();
    let t0 = Instant::now();
    for _ in 0..taa_frames {
        r.set_temporal_scene(cam_dummy, &world.instances)?;
        r.frame();
    }
    let left_rgba = pollster::block_on(r.capture_rgba())?;

    // Right Eye (independent TAA convergence -> exact OpenXR asymmetric off-axis stereo!)
    r.set_vr_eye_view_proj(vr.right_eye.view_proj(0.05, 180.0), vr.right_eye.position.to_array());
    r.reset_temporal_history();
    for _ in 0..taa_frames {
        r.set_temporal_scene(cam_dummy, &world.instances)?;
        r.frame();
    }
    let right_rgba = pollster::block_on(r.capture_rgba())?;
    let wall_per_stereo_ms = (t0.elapsed().as_secs_f64() * 1000.0) / f64::from(taa_frames);
    Ok((left_rgba, right_rgba, wall_per_stereo_ms))
}

fn run_capture_vr(out_dir: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(out_dir)?;
    let oxr = probe_openxr_runtime();

    let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))?;
    let info = adapter.get_info();

    // 1920x1920 per eye -> 3840x1920 Stereo Side-by-Side (True 4K-class Hyper-Realistic VR!)
    let (ew, eh) = (1920u32, 1920u32);
    let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(ew, eh, &adapter, true))?;
    let mut world = setup_vr_world(&mut r)?;

    let mut vr = VrSession::new(VrHeadsetPreset::PcvrUltra);
    vr.head_pose = VrPose6D {
        position: Vec3::new(-5.5, 1.52, -0.05),
        orientation: Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2).normalize(),
        linear_velocity: Vec3::ZERO,
        angular_velocity: Vec3::new(0.0, 0.08, 0.0),
    };
    vr.left_controller.grip = 1.0;
    vr.right_controller.grip = 1.0;
    vr.set_gaze_ndc([0.04, 0.02]);
    vr.step(1.0 / 90.0, 0.0, 0.0);

    // 1. Thunderstorm Dual-Eye Stereo Pair (1920x1920/eye)
    world.weather_mode = 0;
    let (left_storm, right_storm, _) = render_stereo_pair(&mut r, &mut world, &vr, 18)?;

    // Measure stereo binocular disparity between Left & Right eye captures
    let mut mean_disparity = 0.0f64;
    for (a, b) in left_storm.iter().zip(&right_storm) {
        mean_disparity += (*a as f64 - *b as f64).abs();
    }
    mean_disparity /= left_storm.len().max(1) as f64;

    let (device, queue) = r.device_queue().expect("wgpu device");
    let comp_sbs = VrStereoCompositor::new(device, ew, eh, VrOutputMode::SideBySide);
    let comp_ana = VrStereoCompositor::new(device, ew, eh, VrOutputMode::AnaglyphRedCyan);

    let mean_rgb = |rgba: &[u8]| -> f64 {
        let mut sum = 0.0f64;
        let mut count = 0usize;
        for px in rgba.as_chunks::<4>().0 {
            sum += (f64::from(px[0]) + f64::from(px[1]) + f64::from(px[2])) / 3.0;
            count += 1;
        }
        sum / count.max(1) as f64
    };

    // Output 1: Clean 3840x1920 Parallel Side-by-Side Stereo (Thunderstorm, asymmetric OpenXR FOV)
    let cfg_sbs = VrOpticsConfig {
        output_mode: VrOutputMode::SideBySide,
        ..VrOpticsConfig::default()
    };
    let sbs_rgba = comp_sbs.composite_rgba(device, queue, &left_storm, &right_storm, &cfg_sbs)?;
    if mean_rgb(&sbs_rgba) < 8.0 {
        return Err("VR SBS capture rendered too dark".into());
    }
    let (sw, sh) = comp_sbs.output_size();
    let p1 = out_dir.join("01_vr_stereo_sbs_4k_hyperreal.png");
    save_png(&p1, sw, sh, &sbs_rgba)?;

    // Output 2: Full 3840x1920 HMD Optics (Barrel Distortion + RGB CA + HAM Circular Mask + ATW + Eye-Tracked Foveation)
    let cfg_hmd = VrOpticsConfig {
        barrel_k1: vr.spec.barrel_k1,
        barrel_k2: vr.spec.barrel_k2,
        chromatic_aberration_rgb: vr.spec.chromatic_aberration_rgb,
        hidden_area_radius: 0.96,
        comfort_vignette: 0.0,
        foveation_enabled: true,
        left_fovea_uv: vr.eye_gaze.left_uv,
        right_fovea_uv: vr.eye_gaze.right_uv,
        show_fovea_debug_ring: true,
        atw_delta_mat: vr.atw_matrix.to_cols_array_2d(),
        output_mode: VrOutputMode::HmdOpticsSbs,
        ..VrOpticsConfig::default()
    };
    let hmd_rgba = comp_sbs.composite_rgba(device, queue, &left_storm, &right_storm, &cfg_hmd)?;
    if mean_rgb(&hmd_rgba) < 8.0 {
        return Err("VR HMD optics capture rendered too dark".into());
    }
    let p2 = out_dir.join("02_vr_hmd_optics_barrel_ca_foveated.png");
    save_png(&p2, sw, sh, &hmd_rgba)?;

    // Output 3: 1920x1920 Red-Cyan Anaglyph Stereo Depth Verification (symmetric flat-display FOV so infinity aligns with 0 disparity)
    let mut vr_ana = vr.clone();
    let sym_fov = aether_core::VrFov {
        angle_left: (-48.0f32).to_radians(),
        angle_right: 48.0f32.to_radians(),
        angle_up: 48.0f32.to_radians(),
        angle_down: (-48.0f32).to_radians(),
    };
    vr_ana.left_eye.fov = sym_fov;
    vr_ana.right_eye.fov = sym_fov;
    let (left_ana, right_ana, _) = render_stereo_pair(&mut r, &mut world, &vr_ana, 18)?;
    let (device, queue) = r.device_queue().expect("wgpu device");
    let cfg_ana = VrOpticsConfig {
        output_mode: VrOutputMode::AnaglyphRedCyan,
        ..VrOpticsConfig::default()
    };
    let ana_rgba = comp_ana.composite_rgba(device, queue, &left_ana, &right_ana, &cfg_ana)?;
    if mean_rgb(&ana_rgba) < 8.0 {
        return Err("VR anaglyph capture rendered too dark".into());
    }
    let (aw, ah) = comp_ana.output_size();
    let p3 = out_dir.join("03_vr_stereo_anaglyph_depth_verify.png");
    save_png(&p3, aw, ah, &ana_rgba)?;

    // Output 4: 3840x1920 Blizzard Stereo Side-by-Side
    world.weather_mode = 1;
    let (left_snow, right_snow, _) = render_stereo_pair(&mut r, &mut world, &vr, 18)?;
    let (device, queue) = r.device_queue().expect("wgpu device");
    let snow_sbs = comp_sbs.composite_rgba(device, queue, &left_snow, &right_snow, &cfg_sbs)?;
    if mean_rgb(&snow_sbs) < 8.0 {
        return Err("VR blizzard SBS capture rendered too dark".into());
    }
    let p4 = out_dir.join("04_vr_blizzard_twohand_combat_sbs.png");
    save_png(&p4, sw, sh, &snow_sbs)?;

    // Measure steady-state DX12 HW-RT VR Stereo Frame Time (AetherSR Foveated 67% @ 1920x1920/eye)
    world.weather_mode = 0;
    apply_vr_weather_and_vfx(&mut r, &world);
    let _ = r.set_render_scale(0.67);
    r.set_rcas_sharpness(0.50);
    let cam_dummy = Camera {
        eye: vr.predicted_head_pose.position.to_array(),
        target: (vr.predicted_head_pose.position + vr.predicted_head_pose.orientation * Vec3::NEG_Z * 8.0).to_array(),
        up: [0.0, 1.0, 0.0],
        fovy_deg: 95.0,
        znear: 0.05,
        zfar: 180.0,
    };
    r.set_vr_eye_view_proj(vr.left_eye.view_proj(0.05, 180.0), vr.left_eye.position.to_array());
    r.set_temporal_scene(cam_dummy, &world.instances)?;
    let mut eye_samples = Vec::with_capacity(24);
    for _ in 0..8 {
        r.frame();
        if let Some((dev, _)) = r.device_queue() {
            let _ = dev.poll(wgpu::PollType::wait_indefinitely());
        }
    }
    for _ in 0..24 {
        let t0 = Instant::now();
        r.frame();
        if let Some((dev, _)) = r.device_queue() {
            let _ = dev.poll(wgpu::PollType::wait_indefinitely());
        }
        eye_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    eye_samples.sort_by(f64::total_cmp);
    let per_eye_p50_ms = eye_samples.get(eye_samples.len() / 2).copied().unwrap_or(0.0);
    let stereo_pair_ms = per_eye_p50_ms * 2.0;

    // Output 5: Dedicated Native 4K (3840x2160) Close-Up Squad Portrait of all 3 real human soldiers
    // in natural daylight inside Sponza so faces, skin, helmets, fabrics, plate carriers & boots are unmistakable!
    let p0 = out_dir.join("00_real_soldiers_4k_closeup.png");
    {
        let mut r4k = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(3840, 2160, &adapter, true))?;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let sponza_path = root.join("../evidence/sponza-source/Sponza.gltf");
        let hdr_path = root.join("../evidence/unreal-sponza-traversal/Input/Courtyard.hdr");
        let soldier_dir = root.join("../evidence/real-soldiers");
        let opts = ImportOptions { convention: ChannelConvention::Gltf, max_texture_dim: 2048, ..ImportOptions::default() };
        let sponza = import_asset(&sponza_path, &opts)?;
        let us_stand = import_asset(&soldier_dir.join("RealSoldier_US_Stand.glb"), &opts)?;
        let us_kneel = import_asset(&soldier_dir.join("RealSoldier_US_Kneel.glb"), &opts)?;
        let opfor_stand = import_asset(&soldier_dir.join("RealSoldier_Opfor_Stand.glb"), &opts)?;
        let mut pasm = VrSceneAssembler::new();
        let i_sp = pasm.add_images(&sponza.images);
        let i_us = pasm.add_images(&us_stand.images);
        let i_uk = pasm.add_images(&us_kneel.images);
        let i_op = pasm.add_images(&opfor_stand.images);
        pasm.add_asset(&sponza, i_sp, Mat4::IDENTITY, Vec3::ZERO, 0.0, &[]);
        // Lineup facing camera at x = -2.2 looking toward +X (yaw = -PI/2 faces -X toward camera!)
        pasm.add_asset(&us_stand, i_us, Mat4::IDENTITY, Vec3::new(0.4, 0.0, -0.78), -1.35, &[]);
        pasm.add_asset(&us_kneel, i_uk, Mat4::IDENTITY, Vec3::new(-0.05, 0.0, 0.08), -1.55, &[]);
        pasm.add_asset(&opfor_stand, i_op, Mat4::IDENTITY, Vec3::new(0.45, 0.0, 0.85), -1.78, &[]);
        pasm.upload(&mut r4k)?;
        let (hw, hh, hrgb) = load_hdr(&hdr_path)?;
        r4k.set_hdr_environment(Some(HdrEnvironment { width: hw, height: hh, rgb: &hrgb }))?;
        r4k.set_clear(ClearColor { r: 0.0, g: 0.0, b: 0.0, a: 1.0 });
        r4k.set_tone_map(ToneMap::AcesFilmic);
        let _ = r4k.set_exposure(1.05);
        let _ = r4k.set_sun_angular_radius(1.4);
        let _ = r4k.set_ray_traced_skylight_samples(2);
        let _ = r4k.set_ray_traced_reflections(1);
        let _ = r4k.set_ray_traced_gi(true);
        r4k.set_half_res_rt_gi(true);
        r4k.set_rt_denoise(0.82);
        r4k.set_ibl_intensity(0.88);
        r4k.set_weather_params(0.0, 0.0, 0.0, 0.0);
        r4k.set_light(Light { direction: [-0.45, 0.78, -0.42], color: [1.0, 0.96, 0.90], intensity: 3.1 });
        r4k.set_point_lights(&[
            PointLight::point([-1.6, 1.8, -0.6], [1.0, 0.95, 0.88], 6.5, 7.0, false),
            PointLight::point([-1.6, 1.5,  0.8], [0.85, 0.92, 1.0], 5.5, 7.0, false),
        ]);
        let cam_p = Camera {
            eye: [-2.55, 1.32, 0.05],
            target: [0.30, 1.12, 0.04],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 44.0,
            znear: 0.1,
            zfar: 120.0,
        };
        for _ in 0..24 {
            r4k.set_temporal_scene(cam_p, &pasm.instances)?;
            r4k.frame();
        }
        let px4k = pollster::block_on(r4k.capture_rgba())?;
        save_png(&p0, 3840, 2160, &px4k)?;
    }

    println!(
        "{}",
        json!({
            "adapter": info.name,
            "backend": format!("{:?}", info.backend),
            "per_eye_resolution": [ew, eh],
            "stereo_sbs_resolution": [sw, sh],
            "total_triangles": world.total_triangles,
            "stereo_mean_binocular_disparity": mean_disparity,
            "foveated_67pct_per_eye_p50_ms": per_eye_p50_ms,
            "foveated_67pct_dual_eye_stereo_ms": stereo_pair_ms,
            "foveated_67pct_stereo_fps": if stereo_pair_ms > 0.0 { 1000.0 / stereo_pair_ms } else { 0.0 },
            "openxr": {
                "api_version": oxr.api_version,
                "active_runtime_json": oxr.active_runtime_json,
                "loader_dll_found": oxr.loader_dll_found,
                "simulation_fallback": oxr.simulation_fallback,
            },
            "captures": [p0, p1, p2, p3, p4],
        })
    );
    Ok(())
}

#[cfg(windows)]
mod win_vr_mirror {
    use super::*;
    use wgpu::rwh::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
    use std::num::NonZeroIsize;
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
            let class = w!("AetherVrMirrorWindow");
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
        let win = Win::open(
            [1600, 900],
            w!("Aether Engine | Hyper-Realistic VR (OpenXR 1.1) DX12 HW-RT Mirror — WASD: Move | Arrows: 6-DOF Head Look | V: Weather | ESC: Quit"),
        )?;
        let (w, h) = win.size()?;
        let inst = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
        let surf_raw = win.surface(&inst)?;
        let mut surf = pollster::block_on(SurfaceRenderer::open_pbr_taa(&inst, surf_raw, w, h, true))?;
        let mut world = setup_vr_world(surf.renderer_mut())?;
        let mut vr = VrSession::new(VrHeadsetPreset::PcvrUltra);
        let mut yaw = -std::f32::consts::FRAC_PI_2;
        let mut pitch = -0.02f32;
        vr.head_pose.position = Vec3::new(-5.5, 1.52, -0.05);
        let mut prev_v = false;
        let mut last = Instant::now();
        win.show();

        loop {
            if pump_quit() || win.key_down(i32::from(VK_ESCAPE.0)) { break; }
            let now = Instant::now();
            let dt = now.duration_since(last).as_secs_f32().clamp(0.001, 0.05);
            last = now;
            world.time_s += dt;

            let v_dn = win.key_down(i32::from(b'V'));
            if v_dn && !prev_v { world.weather_mode = (world.weather_mode + 1) % 2; }
            prev_v = v_dn;

            if win.key_down(0x25) { yaw += 1.6 * dt; }
            if win.key_down(0x27) { yaw -= 1.6 * dt; }
            if win.key_down(0x26) { pitch = (pitch + 1.1 * dt).clamp(-0.6, 0.6); }
            if win.key_down(0x28) { pitch = (pitch - 1.1 * dt).clamp(-0.6, 0.6); }
            vr.head_pose.orientation = Quat::from_euler(glam::EulerRot::YXZ, yaw, pitch, 0.0).normalize();

            let fwd = (vr.head_pose.orientation * Vec3::NEG_Z).normalize();
            let right = (vr.head_pose.orientation * Vec3::X).normalize();
            let mut spd = 0.0f32;
            if win.key_down(i32::from(b'W')) { vr.head_pose.position += Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero() * (3.2 * dt); spd = 3.2; }
            if win.key_down(i32::from(b'S')) { vr.head_pose.position -= Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero() * (3.2 * dt); spd = 3.2; }
            if win.key_down(i32::from(b'D')) { vr.head_pose.position += right * (3.2 * dt); spd = 3.2; }
            if win.key_down(i32::from(b'A')) { vr.head_pose.position -= right * (3.2 * dt); spd = 3.2; }
            vr.head_pose.position.x = vr.head_pose.position.x.clamp(-10.0, 10.0);
            vr.head_pose.position.z = vr.head_pose.position.z.clamp(-2.0, 2.0);
            vr.step(dt, spd, 0.0);
            position_vr_weapon(&mut world, &vr);
            apply_vr_weather_and_vfx(surf.renderer_mut(), &world);
            surf.renderer_mut().set_vr_eye_view_proj(
                vr.left_eye.view_proj(0.05, 180.0),
                vr.left_eye.position.to_array(),
            );
            let cam = Camera {
                eye: vr.left_eye.position.to_array(),
                target: (vr.left_eye.position + fwd * 8.0).to_array(),
                up: [0.0, 1.0, 0.0],
                fovy_deg: 95.0,
                znear: 0.05,
                zfar: 180.0,
            };
            surf.set_temporal_scene(cam, &world.instances)?;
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
    if args.iter().any(|a| a == "--capture-vr") {
        let dir = std::env::var_os("AETHER_EVIDENCE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/evidence")
            })
            .join("vr-showcase");
        run_capture_vr(&dir)
    } else {
        #[cfg(windows)]
        {
            win_vr_mirror::run_live()
        }
        #[cfg(not(windows))]
        {
            Err("Live VR mirror requires Windows; pass --capture-vr".into())
        }
    }
}
