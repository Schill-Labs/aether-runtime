//! Photorealistic Real-Time 4K DX12 Hardware-Ray-Traced Weather Gunfight Demo.
//!
//! 100% Real Artist-Authored PBR Assets (zero blocky procedural humans/guns):
//! - 262,267-triangle PBR Khronos Sponza Courtyard (`Sponza.gltf`, 70 PBR textures)
//! - Real PBR Rigged Tactical Soldiers (`Soldier_AimStanding.glb`, `Soldier_AimCrouch.glb`)
//! - Real High-Poly PBR Firearms (`AKM.glb` 8.69 MB walnut & blued steel, `M40A1.glb` 3.61 MB sniper)
//! - Live `aether_core::shooter` ballistics, 6-DOF recoil, squad AI + `aether_core::WeatherSystem`
//!   (Thunderstorm rain-slicked RT reflections, volumetric storm clouds, lightning, Blizzard snow)
//! - Full Native 4K (3840x2160) DX12 DXR 1.1 Hardware Ray Tracing (Half-Res Infinite-Bounce RT-GI,
//!   RT Reflections, RT Shadows, SVGF + TAA, 64 Projected Bullet Decals, ACES Filmic).
//!
//! Usage:
//!   gunfight_demo                       # Live interactive DX12 HW-RT Thunderstorm window (1280x720)
//!   gunfight_demo --1080p | --4k        # Live interactive window at 1080p or 4K
//!   gunfight_demo --capture-4k-weather  # Capture 4x Native 4K (3840x2160) weather keyframes + FPS
//!   gunfight_demo --capture-showcase    # Capture 72-frame 720p live animated combat clip

use aether_core::{
    apply_human_pose_overrides, skin_vertices, BallisticCollider, BallisticSim, HitRegTimeline,
    HumanAgent, HumanAutonomySystem, PlayerSnapshot, Skeleton, SkinnedVertex, SoundStimulus,
    SoundStimulusKind, SurfaceMaterial, TacticalSquadAi, WeaponAttachments, WeaponInstance,
    WeaponSpec, WeatherPreset, WeatherSystem, WindField3D,
};
use aether_host::asset_import::{
    import_asset, ChannelConvention, DecodedImage, ImportOptions, ImportedScene,
};
use aether_render::{
    build_photoreal_campfire_hearth, build_photoreal_sandbag_bunker,
    build_photoreal_shelter_cabin, preferred_instance_descriptor, synthesize_pbr_material, Camera,
    CinematicPostConfig, ClearColor, HdrEnvironment, IndexedMaterial, IndexedMesh, Light,
    LocalFogVolume, MaterialExtras, MeshInstance, ParticleGpu, ParticleStreakGpu, PbrTextureSet,
    PhotorealMaterialKind, PointLight, ProceduralBuildingPart, ProjectedDecal, Renderer, RgbaMap,
    SurfaceRenderer, TangentNormalMap, TemporalInstance, ToneMap, Vertex, VolumetricCloudsConfig,
    MAX_PROJECTED_DECALS,
};
use glam::{Mat3, Mat4, Quat, Vec3};
use image::{codecs::hdr::HdrDecoder, ColorType, ImageDecoder};
use serde_json::json;
use std::collections::{HashMap, VecDeque};
use std::error::Error;
use std::fs;
use std::io::{BufWriter, Cursor};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// ============================================================================
// Multi-Asset Real PBR Scene Assembler
// ============================================================================

struct OwnedPartSpec {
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

struct SceneAssembler {
    images: Vec<DecodedImage>,
    parts: Vec<OwnedPartSpec>,
    instances: Vec<TemporalInstance>,
    next_id: u64,
}

impl SceneAssembler {
    fn new() -> Self {
        Self {
            images: Vec::new(),
            parts: Vec::new(),
            instances: Vec::new(),
            next_id: 1,
        }
    }

    /// Append a set of images once and return their base offset.
    fn add_images(&mut self, imgs: &[DecodedImage]) -> usize {
        let base = self.images.len();
        self.images.extend_from_slice(imgs);
        base
    }

    /// Instance an imported GLB/glTF scene with a baked local transform `local_xform` and optional
    /// albedo tint multiplier, skipping any parts whose name contains a substring in `skip_substrs`.
    /// Returns the index range in `self.instances` belonging to this instanced asset.
    fn add_asset_instance(
        &mut self,
        scene: &ImportedScene,
        img_base: usize,
        local_xform: Mat4,
        world_pos: Vec3,
        world_yaw: f32,
        albedo_tint: [f32; 3],
        skip_substrs: &[&str],
    ) -> Range<usize> {
        let start = self.instances.len();
        let nrm_mat = Mat3::from_mat4(local_xform).inverse().transpose();
        for p in &scene.parts {
            let lower = p.name.to_ascii_lowercase();
            if skip_substrs.iter().any(|s| lower.contains(s)) {
                continue;
            }
            let mut verts = Vec::with_capacity(p.mesh.vertices.len());
            for v in &p.mesh.vertices {
                let pos = local_xform.transform_point3(Vec3::from_array(v.position));
                let nrm = (nrm_mat * Vec3::from_array(v.normal)).normalize_or_zero();
                let nrm = if nrm.length_squared() < 1e-6 { Vec3::Y } else { nrm };
                verts.push(Vertex {
                    position: pos.to_array(),
                    normal: nrm.to_array(),
                });
            }
            let mut tangents = Vec::with_capacity(p.tangents.len());
            for t in &p.tangents {
                let tv = (nrm_mat * Vec3::new(t[0], t[1], t[2])).normalize_or_zero();
                tangents.push([tv.x, tv.y, tv.z, t[3]]);
            }
            let albedo = [
                (p.base_color_factor[0] * albedo_tint[0]).clamp(0.0, 1.0),
                (p.base_color_factor[1] * albedo_tint[1]).clamp(0.0, 1.0),
                (p.base_color_factor[2] * albedo_tint[2]).clamp(0.0, 1.0),
            ];
            let mesh = IndexedMesh {
                vertices: verts,
                indices: p.mesh.indices.clone(),
                emission: p.mesh.emission,
            };
            self.parts.push(OwnedPartSpec {
                mesh,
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
                    albedo,
                    metallic: p.metallic_factor,
                    roughness: p.roughness_factor,
                },
            });
            self.next_id += 1;
        }
        start..self.instances.len()
    }

    /// Add procedural PBR building parts (timber/stone cabin, burlap sandbags, campfire hearth)
    /// using cached tileable Albedo + Tangent Normal + Metallic-Roughness texture sets.
    fn add_procedural_building(
        &mut self,
        parts: &[ProceduralBuildingPart],
        mat_cache: &HashMap<PhotorealMaterialKind, (usize, usize, usize, MaterialExtras)>,
    ) -> Range<usize> {
        let start = self.instances.len();
        for p in parts {
            let &(alb_i, nrm_i, mr_i, extras) = &mat_cache[&p.material];
            self.parts.push(OwnedPartSpec {
                mesh: p.mesh.clone(),
                texcoords: p.texcoords.clone(),
                tangents: p.tangents.clone(),
                base_color: Some(alb_i),
                metallic_roughness: Some(mr_i),
                emissive: None,
                normal: Some(nrm_i),
                normal_scale: 1.0,
                alpha_cutoff: 0.0,
                double_sided: false,
                alpha_blend: false,
                extras,
            });
            self.instances.push(TemporalInstance {
                id: self.next_id,
                mesh: MeshInstance {
                    position: [0.0, 0.0, 0.0],
                    scale: 1.0,
                    yaw: 0.0,
                    albedo: [1.0, 1.0, 1.0],
                    metallic: 1.0,
                    roughness: 1.0,
                },
            });
            self.next_id += 1;
        }
        start..self.instances.len()
    }

    fn upload_to_renderer(&self, renderer: &mut Renderer) -> Result<(), Box<dyn Error>> {
        let meshes: Vec<IndexedMesh> = self.parts.iter().map(|p| p.mesh.clone()).collect();
        let extras: Vec<MaterialExtras> = self.parts.iter().map(|p| p.extras).collect();
        let img_map = |opt: Option<usize>| -> Option<RgbaMap<'_>> {
            opt.and_then(|idx| self.images.get(idx)).map(|t| RgbaMap {
                width: t.width,
                height: t.height,
                rgba: &t.rgba,
            })
        };
        let materials: Vec<Option<IndexedMaterial<'_>>> = self
            .parts
            .iter()
            .map(|p| {
                let has_any = p.base_color.is_some()
                    || p.metallic_roughness.is_some()
                    || p.emissive.is_some()
                    || p.normal.is_some()
                    || p.alpha_cutoff > 0.0
                    || p.double_sided
                    || p.alpha_blend;
                if !has_any {
                    return None;
                }
                Some(IndexedMaterial {
                    textures: PbrTextureSet {
                        texcoords: &p.texcoords,
                        base_color: img_map(p.base_color),
                        metallic_roughness: img_map(p.metallic_roughness),
                        emissive: img_map(p.emissive),
                    },
                    normal_map: img_map(p.normal).map(|map| TangentNormalMap {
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
        renderer.set_indexed_materials_with_extras(&meshes, &materials, &extras)?;
        Ok(())
    }
}

// ============================================================================
// Live Physics-Driven Gunfight & Dynamic Weather Simulation
// ============================================================================

#[derive(Clone, Copy)]
struct SparkParticle {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    life: f32,
    size_start: f32,
    size_end: f32,
    color_start: [f32; 3],
    color_end: [f32; 3],
    gravity_scale: f32,
}

#[derive(Clone, Copy)]
struct MuzzleFlashLight {
    pos: Vec3,
    color: [f32; 3],
    intensity: f32,
    radius: f32,
    ttl_s: f32,
    max_ttl_s: f32,
}

struct SkinnedHumanRig {
    skeleton: Skeleton,
    /// Optional root transform (e.g. Mixamo Armature cm->m scale + 90deg X rotation) applied to root joints.
    root_xform: Mat4,
    /// Post-skinning normalization transform so feet sit at Y = 0 and height = ~1.72 m.
    post_xform: Mat4,
    /// If true, lower Mixamo T-pose arms down into a natural combat-ready stance before pose overrides.
    is_mixamo_tpose: bool,
    /// Pairs of `(draw_index, bind_vertices)` updated live every frame via `update_indexed_mesh_vertices`.
    parts: Vec<(usize, Vec<SkinnedVertex>)>,
}

impl SkinnedHumanRig {
    fn from_imported(
        scene: &ImportedScene,
        body_draw_range: Range<usize>,
        root_xform: Mat4,
        post_xform: Mat4,
        is_mixamo_tpose: bool,
    ) -> Self {
        let skeleton = scene.to_skeleton();
        let mut parts = Vec::new();
        for (offset, p) in scene.parts.iter().enumerate() {
            let draw_idx = body_draw_range.start + offset;
            if draw_idx >= body_draw_range.end || p.skin_joints.is_empty() || p.bind_vertices.is_empty() {
                continue;
            }
            let skinned: Vec<SkinnedVertex> = p
                .bind_vertices
                .iter()
                .zip(p.skin_joints.iter().zip(p.skin_weights.iter()))
                .map(|(v, (&joints, &weights))| SkinnedVertex {
                    position: v.position,
                    normal: v.normal,
                    joints,
                    weights,
                })
                .collect();
            parts.push((draw_idx, skinned));
        }
        Self {
            skeleton,
            root_xform,
            post_xform,
            is_mixamo_tpose,
            parts,
        }
    }

    fn apply_live_pose(&self, driver: &aether_core::HumanPoseDriver, renderer: &mut Renderer) {
        if self.parts.is_empty() || self.skeleton.joints.is_empty() {
            return;
        }
        let mut poses = self.skeleton.rest_poses();
        // Drop Mixamo T-pose arms into a natural rifle-ready posture before layering live HumanPoseDriver.
        if self.is_mixamo_tpose {
            for (i, j) in self.skeleton.joints.iter().enumerate() {
                let nm = j.name.to_ascii_lowercase();
                if nm.contains("leftarm") && !nm.contains("fore") {
                    poses[i].rotation = (poses[i].rotation * Quat::from_euler(glam::EulerRot::XYZ, 0.45, 0.25, 0.72)).normalize();
                } else if nm.contains("rightarm") && !nm.contains("fore") {
                    poses[i].rotation = (poses[i].rotation * Quat::from_euler(glam::EulerRot::XYZ, 0.45, -0.25, -0.72)).normalize();
                } else if nm.contains("leftforearm") {
                    poses[i].rotation = (poses[i].rotation * Quat::from_euler(glam::EulerRot::XYZ, 0.0, 0.65, 0.0)).normalize();
                } else if nm.contains("rightforearm") {
                    poses[i].rotation = (poses[i].rotation * Quat::from_euler(glam::EulerRot::XYZ, 0.0, -0.65, 0.0)).normalize();
                }
            }
        }
        apply_human_pose_overrides(&self.skeleton, &mut poses, driver);

        // Compute world matrices with optional root_xform for Mixamo Armature nodes.
        let mut skin_mats = self.skeleton.compute_skin_matrices(&poses);
        let pre_post = self.post_xform * self.root_xform;
        if pre_post != Mat4::IDENTITY {
            for m in &mut skin_mats {
                *m = pre_post * *m;
            }
        }

        for (draw_idx, bind_verts) in &self.parts {
            let deformed = skin_vertices(bind_verts, &skin_mats);
            let verts: Vec<Vertex> = deformed
                .into_iter()
                .map(|(position, normal)| Vertex { position, normal })
                .collect();
            let _ = renderer.update_indexed_mesh_vertices(*draw_idx, &verts);
        }
    }
}

struct OperatorActor {
    id: u32,
    is_alpha: bool,
    base_pos: Vec3,
    pos: Vec3,
    yaw: f32,
    crouching: bool,
    weapon: WeaponInstance,
    burst_cooldown_s: f32,
    burst_left: u8,
    peek_phase: f32,
    /// Instance range covering both the real human PBR parts AND mounted AKM/M40A1 PBR parts!
    inst_range: Range<usize>,
    /// Live skeletal skinning rig driven every frame by `HumanAutonomySystem`.
    rig: SkinnedHumanRig,
    /// Index into `GunfightSim::human_ai.agents`.
    human_idx: usize,
}

#[derive(Clone, Copy)]
struct FragGrenade {
    pos: Vec3,
    vel: Vec3,
    fuse_s: f32,
    active: bool,
}

struct GunfightSim {
    ballistics: BallisticSim,
    squad_bravo: TacticalSquadAi,
    human_ai: HumanAutonomySystem,
    timeline: HitRegTimeline,
    wind: WindField3D,
    weather: WeatherSystem,
    weather_mode: u8, // 0 = Thunderstorm, 1 = Blizzard, 2 = Clear Dusk
    lightning_boost: f32,
    player_weapon: WeaponInstance,
    operators: Vec<OperatorActor>,
    sparks: Vec<SparkParticle>,
    flash_lights: Vec<MuzzleFlashLight>,
    decals: VecDeque<(ProjectedDecal, f32)>,
    smoke_plumes: Vec<(Vec3, f32, f32)>,
    grenade: FragGrenade,
    camera_shake: f32,
    suppression_vignette: f32,
    time_s: f32,
    rng: u32,
    viewmodel_range: Range<usize>,
    total_shots_fired: u64,
    total_impacts: u64,
}

impl GunfightSim {
    fn next_f32(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1664525).wrapping_add(1013904223);
        ((self.rng >> 8) as f32) / ((1u32 << 24) as f32)
    }

    fn next_signed(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }

    fn spawn_spark(&mut self, p: SparkParticle) {
        if self.sparks.len() < 3200 {
            self.sparks.push(p);
        }
    }

    fn trigger_muzzle_vfx(&mut self, muzzle_pos: Vec3, dir: Vec3, is_heavy: bool) {
        let fwd = dir.normalize_or_zero();
        let right = fwd.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(fwd).normalize_or_zero();

        // Smoothly decaying HW RT shadow-casting muzzle flash light (silky 4K penumbra, zero stipple!)
        if self.flash_lights.len() < 2 {
            self.flash_lights.push(MuzzleFlashLight {
                pos: muzzle_pos + fwd * 0.32,
                color: [1.0, 0.62, 0.22],
                intensity: if is_heavy { 36.0 } else { 24.0 },
                radius: 13.0,
                ttl_s: 0.15,
                max_ttl_s: 0.15,
            });
        }

        // Tight directional muzzle flame core + fine micro-sparks (no polka-dot orbs!)
        self.spawn_spark(SparkParticle {
            pos: muzzle_pos + fwd * 0.05,
            vel: fwd * 3.0,
            age: 0.0,
            life: 0.036,
            size_start: if is_heavy { 0.085 } else { 0.062 },
            size_end: 0.012,
            color_start: [30.0, 15.0, 4.0],
            color_end: [10.0, 2.2, 0.25],
            gravity_scale: 0.0,
        });
        for _ in 0..16 {
            let spread_r = self.next_signed() * 0.22;
            let spread_u = self.next_signed() * 0.22;
            let speed = 7.5 + self.next_f32() * 14.0;
            let life = 0.035 + self.next_f32() * 0.055;
            let size_start = 0.008 + self.next_f32() * 0.007;
            let p_dir = (fwd + right * spread_r + up * spread_u).normalize();
            self.spawn_spark(SparkParticle {
                pos: muzzle_pos + fwd * 0.07,
                vel: p_dir * speed,
                age: 0.0,
                life,
                size_start,
                size_end: 0.002,
                color_start: [26.0, 12.0, 2.2],
                color_end: [7.0, 1.5, 0.15],
                gravity_scale: 0.35,
            });
        }
        // Subtle ejected brass casing glint
        let eject_r = 2.4 + self.next_f32() * 0.9;
        let eject_u = 1.6 + self.next_f32() * 0.6;
        self.spawn_spark(SparkParticle {
            pos: muzzle_pos - fwd * 0.44 + right * 0.05,
            vel: right * eject_r + up * eject_u,
            age: 0.0,
            life: 0.42,
            size_start: 0.009,
            size_end: 0.007,
            color_start: [12.0, 8.2, 1.8],
            color_end: [4.0, 2.5, 0.6],
            gravity_scale: 1.0,
        });
    }

    fn trigger_impact_vfx(&mut self, pos: Vec3, normal: Vec3, material: SurfaceMaterial) {
        self.total_impacts += 1;
        let n = normal.normalize_or_zero();
        let ref_up = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        let t1 = n.cross(ref_up).normalize();
        let t2 = n.cross(t1).normalize();

        let decal = ProjectedDecal {
            center: (pos + n * 0.01).to_array(),
            radius: 0.14 + self.next_f32() * 0.08,
            normal: n.to_array(),
            opacity: 0.90,
            color: [0.05, 0.045, 0.04],
            emissive: if matches!(material, SurfaceMaterial::SteelPlate) { 2.0 } else { 1.1 },
        };
        if self.decals.len() >= MAX_PROJECTED_DECALS {
            self.decals.pop_front();
        }
        self.decals.push_back((decal, 0.0));

        // Fine razor-sharp molten stone/steel ricochet flecks (0.006..0.010m, never big balls!)
        let spark_count = if matches!(material, SurfaceMaterial::SteelPlate) { 28 } else { 18 };
        for _ in 0..spark_count {
            let a = self.next_signed() * 0.78;
            let b = self.next_signed() * 0.78;
            let spd = 4.0 + self.next_f32() * 11.0;
            let n_scale = 0.65 + self.next_f32() * 0.8;
            let life = 0.20 + self.next_f32() * 0.36;
            let size_start = 0.006 + self.next_f32() * 0.005;
            let v = (n * n_scale + t1 * a + t2 * b).normalize() * spd;
            self.spawn_spark(SparkParticle {
                pos: pos + n * 0.03,
                vel: v,
                age: 0.0,
                life,
                size_start,
                size_end: 0.002,
                color_start: [30.0, 14.0, 2.4],
                color_end: [6.0, 1.2, 0.1],
                gravity_scale: 1.0,
            });
        }
    }

    fn throw_grenade(&mut self, origin: Vec3, target: Vec3) {
        let delta = target - origin;
        let flight_t = 0.85;
        let vel = Vec3::new(
            delta.x / flight_t,
            (delta.y + 0.5 * 9.81 * flight_t * flight_t) / flight_t,
            delta.z / flight_t,
        );
        self.grenade = FragGrenade {
            pos: origin,
            vel,
            fuse_s: 0.92,
            active: true,
        };
        self.squad_bravo.notify_grenade(target, 7.5);
    }

    fn detonate_grenade(&mut self, pos: Vec3) {
        self.camera_shake = (self.camera_shake + 0.32).min(0.45);
        self.flash_lights.clear();
        self.flash_lights.push(MuzzleFlashLight {
            pos: pos + Vec3::new(0.0, 0.95, 0.0),
            color: [1.0, 0.52, 0.14],
            intensity: 82.0,
            radius: 22.0,
            ttl_s: 0.32,
            max_ttl_s: 0.32,
        });
        if self.decals.len() >= MAX_PROJECTED_DECALS {
            self.decals.pop_front();
        }
        self.decals.push_back((
            ProjectedDecal {
                center: [pos.x, 0.02, pos.z],
                radius: 1.30,
                normal: [0.0, 1.0, 0.0],
                opacity: 0.95,
                color: [0.03, 0.025, 0.02],
                emissive: 3.0,
            },
            0.0,
        ));
        self.smoke_plumes.push((pos + Vec3::new(0.0, 1.2, 0.0), 3.6, 0.0));
        if self.smoke_plumes.len() > 6 {
            self.smoke_plumes.remove(0);
        }
        // Tight incandescent detonation flash + 160 high-speed velocity-stretched shrapnel spark streaks!
        for i in 0..160 {
            let is_core = i < 8;
            let theta = self.next_f32() * std::f32::consts::TAU;
            let elev = if is_core { self.next_f32() * 0.65 } else { 0.05 + self.next_f32() * 1.15 };
            let dir = Vec3::new(theta.cos() * elev.cos(), elev.sin(), theta.sin() * elev.cos()).normalize();
            let spd = if is_core { 1.0 + self.next_f32() * 2.2 } else { 9.0 + self.next_f32() * 20.0 };
            let off_r = self.next_f32() * 0.22;
            let life = if is_core { 0.14 + self.next_f32() * 0.10 } else { 0.35 + self.next_f32() * 0.65 };
            let size_start = if is_core { 0.12 + self.next_f32() * 0.06 } else { 0.010 + self.next_f32() * 0.007 };
            self.spawn_spark(SparkParticle {
                pos: pos + Vec3::new(0.0, 0.28, 0.0) + dir * off_r,
                vel: dir * spd,
                age: 0.0,
                life,
                size_start,
                size_end: if is_core { 0.02 } else { 0.003 },
                color_start: if is_core { [38.0, 16.0, 3.0] } else { [34.0, 14.0, 2.2] },
                color_end: [6.0, 1.0, 0.1],
                gravity_scale: if is_core { -0.15 } else { 1.0 },
            });
        }
    }

    fn fire_player_round(&mut self, muzzle_pos: Vec3, aim_dir: Vec3) {
        if self.player_weapon.ammo_in_mag == 0 {
            self.player_weapon.start_reload();
            return;
        }
        if self
            .player_weapon
            .try_fire(0, muzzle_pos, aim_dir, &mut self.ballistics)
            .is_some()
        {
            self.total_shots_fired += 1;
            self.camera_shake = (self.camera_shake + 0.038).min(0.24);
            self.trigger_muzzle_vfx(muzzle_pos, aim_dir, false);
        }
    }

    fn set_weather_mode(&mut self, mode: u8) {
        self.weather_mode = mode % 3;
        match self.weather_mode {
            0 => {
                let mut w = WeatherSystem::from_preset(WeatherPreset::Thunderstorm);
                w.surface_wetness = 0.94;
                w.puddle_level = 0.85;
                w.snow_coverage = 0.0;
                self.weather = w;
            }
            1 => {
                let mut w = WeatherSystem::from_preset(WeatherPreset::Blizzard);
                w.surface_wetness = 0.22;
                w.puddle_level = 0.10;
                w.snow_coverage = 0.88;
                self.weather = w;
            }
            _ => {
                self.weather = WeatherSystem::from_preset(WeatherPreset::PartlyCloudy);
            }
        }
    }

    fn step(
        &mut self,
        dt_s: f32,
        player_eye: Vec3,
        player_ads: bool,
        instances: &mut [TemporalInstance],
        show_viewmodel: bool,
        cam_fwd: Vec3,
        cam_right: Vec3,
        cam_up: Vec3,
    ) {
        let dt = dt_s.clamp(0.001, 0.05);
        self.time_s += dt;
        self.weather.step(dt, player_eye);
        self.wind = self.weather.wind;
        self.lightning_boost = (self.lightning_boost - dt * 3.8).max(0.0);
        if let Some(l) = self.weather.active_lightning {
            self.lightning_boost = self.lightning_boost.max((l.flash_intensity * 0.22).clamp(0.0, 1.0));
        }
        self.camera_shake = (self.camera_shake - dt * 1.4).max(0.0);
        self.suppression_vignette = (self.suppression_vignette - dt * 0.55).max(0.0);

        self.player_weapon.step(dt, player_ads);

        if self.grenade.active {
            self.grenade.fuse_s -= dt;
            self.grenade.vel.y -= 9.81 * dt;
            self.grenade.pos += self.grenade.vel * dt;
            if self.grenade.pos.y < 0.08 {
                self.grenade.pos.y = 0.08;
                self.grenade.vel.y = -self.grenade.vel.y * 0.35;
                self.grenade.vel.x *= 0.65;
                self.grenade.vel.z *= 0.65;
            }
            if self.grenade.fuse_s <= 0.0 {
                let gpos = self.grenade.pos;
                self.grenade.active = false;
                self.detonate_grenade(gpos);
            }
        }

        self.squad_bravo.step(dt, player_eye);

        let mut pending_shots: Vec<(u32, Vec3, Vec3, bool)> = Vec::new();
        for op_idx in 0..self.operators.len() {
            let is_alpha = self.operators[op_idx].is_alpha;
            self.operators[op_idx].weapon.step(dt, true);
            if self.operators[op_idx].weapon.ammo_in_mag == 0 {
                self.operators[op_idx].weapon.start_reload();
            }

            let phase = self.time_s * 1.35 + self.operators[op_idx].peek_phase;
            let peek_z = phase.sin() * 0.28;
            let mut pos = self.operators[op_idx].base_pos + Vec3::new(0.0, 0.0, peek_z);
            if !is_alpha {
                if let Some(ai) = self
                    .squad_bravo
                    .agents
                    .iter()
                    .find(|a| a.id == self.operators[op_idx].id)
                {
                    if self.operators[op_idx].base_pos.y < 1.0 {
                        pos = Vec3::new(ai.position.x.clamp(2.8, 9.0), 0.0, ai.position.z.clamp(-2.2, 2.2));
                    }
                }
            }
            self.operators[op_idx].pos = pos;

            let target_pos = if is_alpha {
                Vec3::new(5.6 + (phase * 0.7).cos() * 1.4, 1.35 + (phase * 1.3).sin() * 0.3, (phase * 0.9).sin() * 1.4)
            } else {
                Vec3::new(-5.6 + (phase * 0.6).cos() * 1.2, 1.32, (phase * 0.8).sin() * 1.4)
            };
            let to_target = target_pos - (pos + Vec3::new(0.0, 1.25, 0.0));
            let yaw = to_target.x.atan2(to_target.z);
            self.operators[op_idx].yaw = yaw;

            let range = self.operators[op_idx].inst_range.clone();
            for idx in range {
                instances[idx].mesh.position = pos.to_array();
                instances[idx].mesh.yaw = yaw;
            }

            self.operators[op_idx].burst_cooldown_s -= dt;
            if self.operators[op_idx].burst_cooldown_s <= 0.0 {
                if self.operators[op_idx].burst_left == 0 {
                    self.operators[op_idx].burst_left = 3 + (op_idx as u8 % 3);
                    self.operators[op_idx].burst_cooldown_s = 0.08;
                } else {
                    let y_h = if self.operators[op_idx].crouching { 1.05 } else { 1.38 };
                    let fwd = to_target.normalize_or_zero();
                    let muzzle = pos + Vec3::new(0.0, y_h, 0.0) + fwd * 0.86;
                    let is_heavy = self.operators[op_idx].base_pos.y > 2.0;
                    let op_id = self.operators[op_idx].id;
                    if self.operators[op_idx]
                        .weapon
                        .try_fire(op_id, muzzle, fwd, &mut self.ballistics)
                        .is_some()
                    {
                        self.total_shots_fired += 1;
                        pending_shots.push((op_id, muzzle, fwd, is_heavy));
                        self.operators[op_idx].burst_left -= 1;
                        self.operators[op_idx].burst_cooldown_s = if self.operators[op_idx].burst_left == 0 {
                            0.42 + (op_idx as f32) * 0.09
                        } else {
                            0.095
                        };
                    }
                }
            }
        }
        for (op_id, muzzle, dir, is_heavy) in pending_shots {
            self.trigger_muzzle_vfx(muzzle, dir, is_heavy);
            if let Some(op) = self.operators.iter().find(|o| o.id == op_id) {
                if let Some(agent) = self.human_ai.agents.get_mut(op.human_idx) {
                    agent.inject_recoil(if is_heavy { 0.14 } else { 0.08 });
                }
            }
        }

        // Step lifelike HumanAutonomySystem (heart rate, breathing, blinking, acoustic head-turn, shivering, recoil)
        let rain_amt = if self.weather_mode == 0 { 0.95 } else { 0.0 };
        let snow_amt = if self.weather_mode == 1 { 0.90 } else { 0.0 };
        let ambient_temp = match self.weather_mode {
            0 => 7.0,
            1 => -6.0,
            _ => 17.0,
        };
        let shelters = [Vec3::new(1.8, 0.0, -1.65)];
        let campfires = [Vec3::new(-1.8, 0.0, 1.25)];
        let covers = [Vec3::new(-3.4, 0.0, -0.95), Vec3::new(3.7, 0.0, 0.75)];
        let mut sounds = Vec::new();
        for fl in &self.flash_lights {
            sounds.push(SoundStimulus {
                position: fl.pos,
                loudness: 1.0,
                kind: SoundStimulusKind::Gunshot,
            });
        }
        let threats: Vec<Vec3> = self
            .operators
            .iter()
            .filter(|o| !o.is_alpha)
            .map(|o| o.pos)
            .collect();
        for op in &self.operators {
            if let Some(a) = self.human_ai.agents.get_mut(op.human_idx) {
                a.position = op.pos;
                a.facing_yaw_rad = op.yaw;
            }
        }
        let _ = self.human_ai.step(
            dt,
            rain_amt,
            snow_amt,
            ambient_temp,
            &shelters,
            &campfires,
            &covers,
            &threats,
            &sounds,
        );

        let hits: Vec<_> = self.ballistics.step(dt, self.time_s, &self.wind).to_vec();
        for h in hits {
            self.trigger_impact_vfx(h.position, h.normal, h.material);
        }

        let segs: Vec<(u32, Vec3, Vec3)> = self
            .ballistics
            .projectiles
            .iter()
            .map(|p| (p.owner_id, p.prev_position, p.position))
            .collect();
        for (owner, a, b) in segs {
            self.squad_bravo.apply_bullet_whiz(a, b);
            if owner >= 200 && player_eye.distance(b) < 2.8 {
                self.suppression_vignette = (self.suppression_vignette + 0.18).min(0.45);
            }
        }

        let snaps: Vec<PlayerSnapshot> = self
            .operators
            .iter()
            .map(|o| PlayerSnapshot {
                player_id: o.id,
                position: o.pos,
                yaw_rad: o.yaw,
                crouch: if o.crouching { 1.0 } else { 0.0 },
                alive: true,
            })
            .collect();
        self.timeline.record_tick(self.time_s, &snaps);

        for fl in &mut self.flash_lights {
            fl.ttl_s -= dt;
        }
        self.flash_lights.retain(|fl| fl.ttl_s > 0.0);

        for (dec, age) in &mut self.decals {
            *age += dt;
            if dec.emissive > 0.0 {
                dec.emissive = (dec.emissive - dt * 0.9).max(0.0);
            }
        }
        for (_, radius, age) in &mut self.smoke_plumes {
            *age += dt;
            *radius = (*radius + dt * 0.25).min(5.2);
        }

        for s in &mut self.sparks {
            s.age += dt;
            s.vel.y -= 9.81 * s.gravity_scale * dt;
            s.vel *= (1.0 - 0.85 * dt).max(0.0);
            s.pos += s.vel * dt;
            if s.pos.y < 0.03 && s.vel.y < 0.0 {
                s.pos.y = 0.03;
                s.vel.y = -s.vel.y * 0.42;
                s.vel.x *= 0.72;
                s.vel.z *= 0.72;
            }
        }
        self.sparks.retain(|s| s.age < s.life);

        // Position Real 8.69 MB PBR AKM First-Person Viewmodel!
        if show_viewmodel {
            let ads = self.player_weapon.ads_blend;
            let kick = self.player_weapon.recoil.pos[2];
            let sway_x = (self.time_s * 1.8).sin() * 0.004 * (1.0 - 0.7 * ads);
            let sway_y = (self.time_s * 3.6).cos() * 0.003 * (1.0 - 0.7 * ads);
            let right_off = 0.16 * (1.0 - ads) + sway_x;
            let down_off = -0.145 * (1.0 - 0.42 * ads) + sway_y;
            let fwd_off = 0.48 - kick * 0.75;
            let vm_pos = player_eye + cam_fwd * fwd_off + cam_right * right_off + cam_up * down_off;
            let vm_yaw = cam_fwd.x.atan2(cam_fwd.z) + self.player_weapon.recoil.rot[1] * 0.35;
            for idx in self.viewmodel_range.clone() {
                instances[idx].mesh.position = vm_pos.to_array();
                instances[idx].mesh.yaw = vm_yaw;
                instances[idx].mesh.scale = 1.0;
            }
        } else {
            for idx in self.viewmodel_range.clone() {
                instances[idx].mesh.position = [0.0, -60.0, 0.0];
            }
        }
    }

    /// Soft volumetric billboard particles: muzzle flames, campfire embers, and blizzard snowflakes.
    fn build_gpu_particles(&self) -> Vec<ParticleGpu> {
        let mut out = Vec::with_capacity(640);

        // 1. Soft muzzle flame cores & slow embers (fast sparks/tracers/rain use velocity-stretched ribbons!)
        for s in &self.sparks {
            if s.vel.length_squared() > 25.0 {
                continue;
            }
            let t = (s.age / s.life.max(1e-4)).clamp(0.0, 1.0);
            let sz = s.size_start + (s.size_end - s.size_start) * t;
            let c = [
                s.color_start[0] + (s.color_end[0] - s.color_start[0]) * t,
                s.color_start[1] + (s.color_end[1] - s.color_start[1]) * t,
                s.color_start[2] + (s.color_end[2] - s.color_start[2]) * t,
            ];
            let alpha = (1.0 - t * t).clamp(0.0, 1.0);
            out.push(ParticleGpu {
                pos_size: [s.pos.x, s.pos.y, s.pos.z, sz],
                color_alpha: [c[0], c[1], c[2], alpha],
            });
        }

        // 2. Warm rising campfire hearth embers at (-1.8, 0.12, 1.25)
        for i in 0..32u32 {
            let phase = (self.time_s * (0.55 + (i % 5) as f32 * 0.12) + i as f32 * 0.37).fract();
            let ang = i as f32 * 2.399 + self.time_s * 1.4;
            let rad = 0.08 + phase * 0.24;
            let px = -1.8 + ang.cos() * rad;
            let py = 0.16 + phase * 1.35;
            let pz = 1.25 + ang.sin() * rad;
            let fade = (1.0 - phase) * (phase * 6.0).min(1.0);
            out.push(ParticleGpu {
                pos_size: [px, py, pz, 0.012 * (1.0 - 0.5 * phase)],
                color_alpha: [16.0 * fade, 5.2 * fade, 0.7 * fade, 0.9 * fade],
            });
        }

        // 3. Blizzard snowflakes (rain uses crisp velocity-stretched ribbons below!)
        if self.weather_mode == 1 {
            let wind_v = self.weather.wind.sample(Vec3::new(0.0, 3.0, 0.0), self.time_s);
            for i in 0..420u32 {
                let h1 = i.wrapping_mul(2654435761) ^ 0x517CC1B7;
                let h2 = h1.wrapping_mul(2246822519);
                let h3 = h2.wrapping_mul(3266489917);
                let rx = ((h1 & 0xFFFF) as f32 / 65535.0) * 18.0 - 9.0;
                let rz = ((h2 & 0xFFFF) as f32 / 65535.0) * 4.2 - 2.1;
                let ry0 = ((h3 & 0xFFFF) as f32 / 65535.0) * 9.5;
                let y = (ry0 - self.time_s * 1.6).rem_euclid(9.5) + 0.20;
                let x = (rx + self.time_s * wind_v.x * 0.06 + 9.0).rem_euclid(18.0) - 9.0;
                let z = (rz + (self.time_s * 1.4 + i as f32).sin() * 0.35).clamp(-2.3, 2.3);
                out.push(ParticleGpu {
                    pos_size: [x, y, z, 0.008 + (i % 3) as f32 * 0.0025],
                    color_alpha: [1.35, 1.50, 1.80, 0.45],
                });
            }
        }
        out
    }

    /// Velocity-stretched camera-aligned streak ribbons: supersonic ballistic tracers,
    /// incandescent ricochet spark arcs, and wind-slanted rain streaks (zero circular dots!).
    fn build_gpu_streaks(&self) -> Vec<ParticleStreakGpu> {
        let mut out = Vec::with_capacity(self.ballistics.projectiles.len() + self.sparks.len() + 420);

        // 1. Supersonic golden-orange ballistic tracer needles
        for p in &self.ballistics.projectiles {
            let dir = p.velocity.normalize_or_zero();
            let streak_len = (p.velocity.length() * 0.0032).clamp(0.55, 2.10);
            let tail = p.position - dir * streak_len;
            out.push(ParticleStreakGpu {
                start_width: [p.position.x, p.position.y, p.position.z, 0.012],
                end_sharpness: [tail.x, tail.y, tail.z, 2.6],
                color_alpha: [36.0, 14.5, 2.4, 0.98],
            });
        }

        // 2. Incandescent velocity-stretched ricochet & muzzle spark streaks
        for s in &self.sparks {
            let spd = s.vel.length();
            if spd <= 5.0 {
                continue;
            }
            let t = (s.age / s.life.max(1e-4)).clamp(0.0, 1.0);
            let alpha = (1.0 - t * t).clamp(0.0, 1.0);
            let tail = s.pos - s.vel * 0.032;
            let c = [
                s.color_start[0] + (s.color_end[0] - s.color_start[0]) * t,
                s.color_start[1] + (s.color_end[1] - s.color_start[1]) * t,
                s.color_start[2] + (s.color_end[2] - s.color_start[2]) * t,
            ];
            out.push(ParticleStreakGpu {
                start_width: [s.pos.x, s.pos.y, s.pos.z, (s.size_start * 0.75).max(0.0045)],
                end_sharpness: [tail.x, tail.y, tail.z, 2.2],
                color_alpha: [c[0], c[1], c[2], alpha],
            });
        }

        // 3. Razor-sharp wind-slanted thunderstorm rain streaks
        if self.weather_mode == 0 {
            let wind_v = self.weather.wind.sample(Vec3::new(0.0, 3.0, 0.0), self.time_s);
            let fall_dir = Vec3::new(wind_v.x * 0.16, -15.5, wind_v.z * 0.14).normalize();
            let flash_tint = 1.0 + self.lightning_boost * 2.1;
            for i in 0..380u32 {
                let h1 = i.wrapping_mul(2654435761) ^ 0x517CC1B7;
                let h2 = h1.wrapping_mul(2246822519);
                let h3 = h2.wrapping_mul(3266489917);
                let rx = ((h1 & 0xFFFF) as f32 / 65535.0) * 18.0 - 9.0;
                let rz = ((h2 & 0xFFFF) as f32 / 65535.0) * 4.2 - 2.1;
                let ry0 = ((h3 & 0xFFFF) as f32 / 65535.0) * 9.5;
                let y = (ry0 - self.time_s * 13.0).rem_euclid(9.5) + 0.18;
                let x = (rx + self.time_s * fall_dir.x * 3.0 + 9.0).rem_euclid(18.0) - 9.0;
                let z = (rz + (self.time_s * 1.4 + i as f32).sin() * 0.03).clamp(-2.3, 2.3);
                let head = Vec3::new(x, y, z);
                let tail = head - fall_dir * (0.36 + (i % 4) as f32 * 0.08);
                out.push(ParticleStreakGpu {
                    start_width: [head.x, head.y, head.z, 0.0028],
                    end_sharpness: [tail.x, tail.y, tail.z, 1.8],
                    color_alpha: [0.58 * flash_tint, 0.78 * flash_tint, 1.15 * flash_tint, 0.42],
                });
            }
        }
        out
    }

    fn build_point_lights(&self, base_braziers: &[PointLight]) -> Vec<PointLight> {
        let mut lights = base_braziers.to_vec();
        for fl in &self.flash_lights {
            let decay = (fl.ttl_s / fl.max_ttl_s.max(1e-4)).clamp(0.0, 1.0);
            lights.push(PointLight::point(
                fl.pos.to_array(),
                fl.color,
                fl.intensity * decay * decay,
                fl.radius,
                true,
            ));
        }
        lights
    }

    fn build_decals(&self) -> Vec<ProjectedDecal> {
        self.decals.iter().map(|(d, _)| *d).collect()
    }

    fn build_smoke_volumes(&self) -> Vec<LocalFogVolume> {
        let mut vols = vec![
            LocalFogVolume {
                center: [-0.8, 1.2, -0.2],
                radius: 2.6,
                color: [0.64, 0.58, 0.52],
                density: 0.022,
            },
            LocalFogVolume {
                center: [3.2, 1.5, 0.4],
                radius: 3.0,
                color: [0.68, 0.58, 0.48],
                density: 0.026,
            },
        ];
        for &(pos, rad, age) in &self.smoke_plumes {
            let fade = (1.0 - age / 8.0).clamp(0.0, 1.0);
            if fade > 0.05 && vols.len() < aether_render::MAX_LOCAL_FOG_VOLUMES {
                vols.push(LocalFogVolume {
                    center: [pos.x, pos.y + age * 0.22, pos.z],
                    radius: rad,
                    color: [0.44, 0.40, 0.36],
                    density: 0.13 * fade,
                });
            }
        }
        vols
    }
}

// ============================================================================
// Scene Loader: 100% Real Artist-Authored PBR Models (Sponza + Soldiers + AKM/M40A1)
// ============================================================================

fn load_hdr_panorama(path: &Path) -> Result<(u32, u32, Vec<[f32; 3]>), Box<dyn Error>> {
    let bytes = fs::read(path)?;
    let decoder = HdrDecoder::new(Cursor::new(bytes))?;
    if decoder.color_type() != ColorType::Rgb32F {
        return Err("expected Rgb32F HDR image".into());
    }
    let (w, h) = decoder.dimensions();
    let mut raw = vec![0u8; decoder.total_bytes() as usize];
    decoder.read_image(&mut raw)?;
    let floats: &[f32] = bytemuck::cast_slice(&raw);
    let mut rgb = Vec::with_capacity((w * h) as usize);
    for c in floats.chunks_exact(3) {
        rgb.push([c[0].max(0.0), c[1].max(0.0), c[2].max(0.0)]);
    }
    Ok((w, h, rgb))
}

fn save_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), Box<dyn Error>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = fs::File::create(path)?;
    let w = BufWriter::new(file);
    let mut enc = png::Encoder::new(w, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header()?;
    writer.write_image_data(rgba)?;
    Ok(())
}

struct LoadedGunfightWorld {
    instances: Vec<TemporalInstance>,
    sim: GunfightSim,
    base_braziers: Vec<PointLight>,
    total_triangles: usize,
}

fn setup_gunfight_scene(renderer: &mut Renderer) -> Result<LoadedGunfightWorld, Box<dyn Error>> {
    let engine_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sponza_path = engine_root.join("../evidence/sponza-source/Sponza.gltf");
    let hdr_path = engine_root.join("../evidence/unreal-sponza-traversal/Input/Courtyard.hdr");
    let human_dir = engine_root.join("../evidence/human-assets");
    let olive_stand_path = human_dir.join("Operator_Olive_Stand.glb");
    let olive_crouch_path = human_dir.join("Operator_Olive_Crouch.glb");
    let slate_stand_path = human_dir.join("Operator_Slate_Stand.glb");
    let slate_crouch_path = human_dir.join("Operator_Slate_Crouch.glb");
    let barrel_path = human_dir.join("ExplodingBarrel_png.glb");
    let akm_path = Path::new(r"C:\Users\mikes\Documents\ChatGPT\Gun building harness\Examples\AKM\Builds\Default\AKM.glb");
    let m40_path = Path::new(r"C:\Users\mikes\Documents\ChatGPT\Gun building harness\Examples\M40A1\Builds\Default\M40A1.glb");

    let opts = ImportOptions {
        convention: ChannelConvention::Gltf,
        max_texture_dim: 2048,
        ..ImportOptions::default()
    };

    let sponza = import_asset(&sponza_path, &opts)?;
    let olive_stand = import_asset(&olive_stand_path, &opts)?;
    let olive_crouch = import_asset(&olive_crouch_path, &opts)?;
    let slate_stand = import_asset(&slate_stand_path, &opts)?;
    let slate_crouch = import_asset(&slate_crouch_path, &opts)?;
    let barrel = import_asset(&barrel_path, &opts)?;
    let akm = import_asset(&akm_path, &opts)?;
    let m40 = import_asset(&m40_path, &opts)?;

    let mut asm = SceneAssembler::new();
    let img_sponza = asm.add_images(&sponza.images);
    let img_o_stand = asm.add_images(&olive_stand.images);
    let img_o_crouch = asm.add_images(&olive_crouch.images);
    let img_s_stand = asm.add_images(&slate_stand.images);
    let img_s_crouch = asm.add_images(&slate_crouch.images);
    let img_barrel = asm.add_images(&barrel.images);
    let img_akm = asm.add_images(&akm.images);
    let img_m40 = asm.add_images(&m40.images);

    // Synthesize tileable 256x256 photoreal PBR material sets (Albedo + Tangent Normal + Metallic-Roughness)
    // for the timber/stone field shelter, sculpted burlap sandbag bunkers, and campfire hearth.
    let mut mat_cache: HashMap<PhotorealMaterialKind, (usize, usize, usize, MaterialExtras)> =
        HashMap::new();
    for (idx, kind) in [
        PhotorealMaterialKind::WeatheredTimber,
        PhotorealMaterialKind::MasonryStone,
        PhotorealMaterialKind::CorrugatedSteel,
        PhotorealMaterialKind::BurlapSandbag,
    ]
    .into_iter()
    .enumerate()
    {
        let tex = synthesize_pbr_material(kind, 256, 700 + idx as u32);
        let alb_i = asm.images.len();
        asm.images.push(DecodedImage {
            width: tex.width,
            height: tex.height,
            rgba: tex.albedo_rgba,
        });
        let nrm_i = asm.images.len();
        asm.images.push(DecodedImage {
            width: tex.width,
            height: tex.height,
            rgba: tex.normal_rgba,
        });
        let mr_i = asm.images.len();
        asm.images.push(DecodedImage {
            width: tex.width,
            height: tex.height,
            rgba: tex.metallic_roughness_rgba,
        });
        mat_cache.insert(kind, (alb_i, nrm_i, mr_i, tex.extras));
    }

    // 1. 262,267-triangle PBR Khronos Sponza Courtyard
    asm.add_asset_instance(&sponza, img_sponza, Mat4::IDENTITY, Vec3::ZERO, 0.0, [1.0, 1.0, 1.0], &[]);

    // 1B. Photorealistic PBR Survival Architecture & Cover inside the Courtyard:
    // - Weathered timber + masonry stone field shelter cabin along north colonnade edge
    let shelter_parts = build_photoreal_shelter_cabin([1.6, 0.0, -1.55], -0.18, 2.35, 1.75, 2.30);
    asm.add_procedural_building(&shelter_parts, &mat_cache);
    // - Sculpted burlap sandbag bunkers with woven tangent normals & timber stakes
    let bunker_west = build_photoreal_sandbag_bunker([-3.2, 0.0, -0.85], 1.38, 4, 3);
    asm.add_procedural_building(&bunker_west, &mat_cache);
    let bunker_east = build_photoreal_sandbag_bunker([3.4, 0.0, 0.72], -1.42, 4, 3);
    asm.add_procedural_building(&bunker_east, &mat_cache);
    // - Survival campfire hearth (masonry stones + split firewood + glowing coal bed)
    let campfire_parts = build_photoreal_campfire_hearth([-1.8, 0.0, 1.25]);
    asm.add_procedural_building(&campfire_parts, &mat_cache);
    // - Real PBR steel barrels (ExplodingBarrel_png.glb normalized to 0.92 m height)
    let barrel_h = (barrel.bounds_max[1] - barrel.bounds_min[1]).max(1e-3);
    let barrel_scale = 0.92 / barrel_h;
    let barrel_xform = Mat4::from_scale(Vec3::splat(barrel_scale))
        * Mat4::from_translation(Vec3::new(
            -(barrel.bounds_min[0] + barrel.bounds_max[0]) * 0.5,
            -barrel.bounds_min[1],
            -(barrel.bounds_min[2] + barrel.bounds_max[2]) * 0.5,
        ));
    asm.add_asset_instance(&barrel, img_barrel, barrel_xform, Vec3::new(-2.85, 0.0, 0.15), 0.4, [1.0, 1.0, 1.0], &[]);
    asm.add_asset_instance(&barrel, img_barrel, barrel_xform, Vec3::new(3.15, 0.0, -0.35), -0.9, [1.0, 1.0, 1.0], &[]);

    // Ballistic colliders matching Sponza's marble courtyard floor & limestone colonnade pillars
    let mut ballistics = BallisticSim::new();
    ballistics.add_collider(BallisticCollider {
        id: 1,
        min: Vec3::new(-16.0, -0.5, -10.0),
        max: Vec3::new(16.0, 0.02, 10.0),
        material: SurfaceMaterial::Concrete,
    });
    let mut col_id = 10u32;
    for px in [-8.2_f32, -4.8, -1.5, 1.8, 5.1, 8.4] {
        for pz in [-2.3_f32, 2.3] {
            ballistics.add_collider(BallisticCollider {
                id: col_id,
                min: Vec3::new(px - 0.48, 0.0, pz - 0.48),
                max: Vec3::new(px + 0.48, 4.5, pz + 0.48),
                material: SurfaceMaterial::Concrete,
            });
            col_id += 1;
        }
    }

    // Rifle local rotation: AKM.glb & M40A1.glb have muzzle along +X -> rotate -90 deg around Y to face +Z!
    let gun_to_plus_z = Mat4::from_rotation_y(-std::f32::consts::FRAC_PI_2);
    let skip_fx = ["casingfx", "trailfx", "fxbrass", "fxtracer"];

    // 2. 6 Matte Tactical PBR Human Operators (Ranger-Olive Alpha vs Urban-Slate Bravo)
    //    holding Real High-Poly PBR AKM.glb / M40A1.glb squarely in both hands!
    // (id, is_alpha, pos, crouching, tint, use_m40, phase, name)
    let op_configs: [(u32, bool, Vec3, bool, [f32; 3], bool, f32, &str); 6] = [
        // Alpha Squad (West side beside sandbags & campfire)
        (101, true,  Vec3::new(-3.8, 0.0, -0.82), true,  [1.00, 1.00, 1.00], false, 0.0, "Marcus"),
        (102, true,  Vec3::new(-3.3, 0.0,  1.05), false, [1.00, 1.00, 1.00], false, 1.9, "Elena"),
        (103, true,  Vec3::new(-6.2, 0.0,  0.85), false, [0.96, 0.98, 1.00], false, 3.7, "Devon"),
        // Bravo Squad (East side beside shelter cabin & sandbags + 2nd-floor balcony sniper with M40A1)
        (201, false, Vec3::new( 4.0, 0.0,  0.70), true,  [1.00, 1.00, 1.00], false, 0.7, "Viktor"),
        (202, false, Vec3::new( 3.2, 0.0, -0.95), false, [1.00, 1.00, 1.00], false, 2.4, "Maya"),
        (203, false, Vec3::new( 5.4, 4.55, -2.35), true, [1.00, 1.00, 1.00], true,  4.2, "Sniper"),
    ];

    let mut squad_bravo = TacticalSquadAi::new();
    squad_bravo.add_cover(1, Vec3::new(4.0, 0.0, 0.70), Vec3::NEG_X, false);
    squad_bravo.add_cover(2, Vec3::new(3.2, 0.0, -0.95), Vec3::NEG_X, false);
    squad_bravo.add_cover(3, Vec3::new(7.2, 0.0, 0.15), Vec3::NEG_X, true);

    let mut human_ai = HumanAutonomySystem::new();
    let mut operators = Vec::new();
    for (id, is_alpha, pos, crouching, tint, use_m40, phase, name) in op_configs {
        let yaw = if is_alpha { std::f32::consts::FRAC_PI_2 } else { -std::f32::consts::FRAC_PI_2 };
        let (h_scene, h_img) = match (is_alpha, crouching) {
            (true, true) => (&olive_crouch, img_o_crouch),
            (true, false) => (&olive_stand, img_o_stand),
            (false, true) => (&slate_crouch, img_s_crouch),
            (false, false) => (&slate_stand, img_s_stand),
        };
        let r_body = asm.add_asset_instance(h_scene, h_img, Mat4::IDENTITY, pos, yaw, tint, &[]);
        let rig = SkinnedHumanRig::from_imported(h_scene, r_body.clone(), Mat4::IDENTITY, Mat4::IDENTITY, false);

        // Mount real PBR AKM.glb or M40A1.glb squarely into the operator's two-handed grip!
        let gun_off = if crouching {
            Vec3::new(-0.12, 1.05, 0.36)
        } else {
            Vec3::new(-0.10, 1.38, 0.34)
        };
        let gun_xform = Mat4::from_translation(gun_off) * gun_to_plus_z * Mat4::from_scale(Vec3::splat(1.02));
        let (g_scene, g_img, wspec) = if use_m40 {
            (&m40, img_m40, WeaponSpec::m24_sniper())
        } else {
            (&akm, img_akm, WeaponSpec::ak74m_rifle())
        };
        let r_gun = asm.add_asset_instance(g_scene, g_img, gun_xform, pos, yaw, [1.0, 1.0, 1.0], &skip_fx);
        let inst_range = r_body.start..r_gun.end;

        let human_idx = human_ai.add_agent(HumanAgent::new(
            id,
            name,
            if is_alpha { 0 } else { 1 },
            pos,
            yaw,
        ));
        if !is_alpha && pos.y < 1.0 {
            squad_bravo.spawn_agent(id, pos);
        }
        operators.push(OperatorActor {
            id,
            is_alpha,
            base_pos: pos,
            pos,
            yaw,
            crouching,
            weapon: WeaponInstance::new(wspec, WeaponAttachments { foregrip: true, ..Default::default() }),
            burst_cooldown_s: 0.05 + phase * 0.05,
            burst_left: 0,
            peek_phase: phase,
            inst_range,
            rig,
            human_idx,
        });
    }

    // 3. Real 8.69 MB PBR AKM First-Person Viewmodel (blued steel + walnut furniture!)
    let vm_xform = Mat4::from_rotation_x(-0.025)
        * Mat4::from_rotation_z(-0.04)
        * gun_to_plus_z
        * Mat4::from_scale(Vec3::splat(1.0));
    let viewmodel_range = asm.add_asset_instance(
        &akm,
        img_akm,
        vm_xform,
        Vec3::new(0.0, -60.0, 0.0),
        0.0,
        [1.0, 1.0, 1.0],
        &skip_fx,
    );

    let total_triangles: usize = asm.parts.iter().map(|p| p.mesh.indices.len() / 3).sum();
    asm.upload_to_renderer(renderer)?;

    // Lighting: Moody Courtyard.hdr + Storm Sky + Warm Shelter Lantern + Campfire Hearth + Sponza Braziers
    let (hdr_w, hdr_h, hdr_rgb) = load_hdr_panorama(&hdr_path)?;
    renderer.set_hdr_environment(Some(HdrEnvironment {
        width: hdr_w,
        height: hdr_h,
        rgb: &hdr_rgb,
    }))?;
    renderer.set_ibl_intensity(0.48);
    renderer.set_clear(ClearColor { r: 0.0, g: 0.0, b: 0.0, a: 1.0 });
    renderer.set_light(Light {
        direction: [-0.28, 0.84, 0.42],
        color: [0.68, 0.78, 0.96],
        intensity: 1.85,
    });
    let _ = renderer.set_sun_angular_radius(1.4);

    let base_braziers = vec![
        // Warm campfire hearth firelight (casts warm orange bounce onto nearby human faces & wet stone!)
        PointLight::point([-1.8, 0.55, 1.25], [1.0, 0.48, 0.14], 12.0, 8.5, false),
        // Warm interior shelter cabin lantern light
        PointLight::point([1.6, 1.75, -1.45], [1.0, 0.64, 0.28], 10.0, 7.5, false),
        // Courtyard braziers
        PointLight::point([-5.8, 1.65, -2.5], [1.0, 0.52, 0.16], 5.5, 8.0, false),
        PointLight::point([ 5.8, 1.65,  2.5], [1.0, 0.52, 0.16], 5.5, 8.0, false),
    ];
    renderer.set_point_lights(&base_braziers);

    // Full Native 4K DX12 Hardware RT Pipeline
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    renderer.set_tone_map(ToneMap::AcesFilmic);
    let _ = renderer.set_exposure(0.96);
    let _ = renderer.set_ray_traced_skylight_samples(4);
    let _ = renderer.set_ray_traced_reflections(1);
    let _ = renderer.set_ray_traced_gi(true);
    renderer.set_rt_denoise(0.85);

    let mut storm = WeatherSystem::from_preset(WeatherPreset::Thunderstorm);
    storm.surface_wetness = 0.94;
    storm.puddle_level = 0.85;
    storm.snow_coverage = 0.0;

    let sim = GunfightSim {
        ballistics,
        squad_bravo,
        human_ai,
        timeline: HitRegTimeline::new(64),
        wind: storm.wind,
        weather: storm,
        weather_mode: 0,
        lightning_boost: 0.0,
        player_weapon: WeaponInstance::new(
            WeaponSpec::ak74m_rifle(),
            WeaponAttachments {
                optic_zoom: 1.8,
                foregrip: true,
                muzzle_brake: true,
                ..Default::default()
            },
        ),
        operators,
        sparks: Vec::with_capacity(1024),
        flash_lights: Vec::new(),
        decals: VecDeque::with_capacity(MAX_PROJECTED_DECALS),
        smoke_plumes: Vec::new(),
        grenade: FragGrenade {
            pos: Vec3::ZERO,
            vel: Vec3::ZERO,
            fuse_s: 0.0,
            active: false,
        },
        camera_shake: 0.0,
        suppression_vignette: 0.0,
        time_s: 0.0,
        rng: 0x1337_BEEF,
        viewmodel_range,
        total_shots_fired: 0,
        total_impacts: 0,
    };

    Ok(LoadedGunfightWorld {
        instances: asm.instances,
        sim,
        base_braziers,
        total_triangles,
    })
}

fn camera_basis(eye: Vec3, target: Vec3) -> (Vec3, Vec3, Vec3) {
    let fwd = (target - eye).normalize_or_zero();
    let right = fwd.cross(Vec3::Y).normalize_or_zero();
    let up = right.cross(fwd).normalize_or_zero();
    (fwd, right, up)
}

fn push_frame_vfx(
    renderer: &mut Renderer,
    world: &LoadedGunfightWorld,
    nvg: bool,
    thermal: bool,
    ads: bool,
) {
    // Live per-frame GPU vertex skinning for all real human characters!
    for op in &world.sim.operators {
        if let Some(agent) = world.sim.human_ai.agents.get(op.human_idx) {
            op.rig.apply_live_pose(&agent.pose, renderer);
        }
    }
    let parts = world.sim.build_gpu_particles();
    renderer.set_particles(&parts);
    let streaks = world.sim.build_gpu_streaks();
    renderer.set_particle_streaks(&streaks);
    let pls = world.sim.build_point_lights(&world.base_braziers);
    renderer.set_point_lights(&pls);
    let decs = world.sim.build_decals();
    renderer.set_decals(&decs);
    let smoke = world.sim.build_smoke_volumes();
    renderer.set_local_fog_volumes(&smoke);

    let w = &world.sim.weather;
    let lb = world.sim.lightning_boost;
    renderer.set_weather_params(
        world.sim.time_s,
        w.surface_wetness,
        w.snow_coverage,
        w.puddle_level,
    );
    if !nvg {
        match world.sim.weather_mode {
            0 => {
                renderer.set_ibl_intensity(0.45 + lb * 0.72);
                renderer.set_light(Light {
                    direction: [-0.28, 0.84, 0.42],
                    color: [0.68 + lb * 0.10, 0.78 + lb * 0.14, 0.96 + lb * 0.04],
                    intensity: 1.95 + lb * 4.4,
                });
                renderer.set_atmosphere(
                    0.0048,
                    0.12,
                    [0.24 + lb * 0.28, 0.30 + lb * 0.34, 0.42 + lb * 0.42],
                    0.16,
                    0.35,
                );
                renderer.set_volumetric_clouds(VolumetricCloudsConfig {
                    coverage: 0.92,
                    density: 1.55,
                    altitude_m: 850.0,
                    time_s: world.sim.time_s * 1.6 + 12.0,
                    wind_xz: [18.0, 8.0],
                    silver_lining: 0.55 + lb * 1.4,
                    steps: 20,
                });
            }
            1 => {
                renderer.set_ibl_intensity(0.64);
                renderer.set_light(Light {
                    direction: [-0.30, 0.78, 0.45],
                    color: [0.80, 0.88, 1.0],
                    intensity: 2.35,
                });
                renderer.set_atmosphere(0.010, 0.10, [0.62, 0.70, 0.80], 0.20, 0.30);
                renderer.set_volumetric_clouds(VolumetricCloudsConfig {
                    coverage: 0.96,
                    density: 1.40,
                    altitude_m: 780.0,
                    time_s: world.sim.time_s * 2.1 + 24.0,
                    wind_xz: [24.0, 11.0],
                    silver_lining: 0.85,
                    steps: 20,
                });
            }
            _ => {
                renderer.set_ibl_intensity(0.72);
                renderer.set_light(Light {
                    direction: [-0.28, 0.84, 0.42],
                    color: [1.0, 0.86, 0.70],
                    intensity: 3.3,
                });
                renderer.set_atmosphere(0.0032, 0.12, [0.64, 0.54, 0.44], 0.16, 0.42);
                renderer.set_volumetric_clouds(VolumetricCloudsConfig {
                    coverage: 0.42,
                    density: 0.85,
                    altitude_m: 1350.0,
                    time_s: world.sim.time_s + 6.0,
                    wind_xz: [7.0, 3.0],
                    silver_lining: 1.25,
                    steps: 18,
                });
            }
        }
    }

    renderer.set_cinematic_post(CinematicPostConfig {
        dof_focus_distance: 9.5,
        dof_aperture: 0.0,
        motion_blur_strength: 0.18,
        motion_blur_max_px: 10.0,
        damage_vignette: world.sim.suppression_vignette,
        scope_zoom_mask: if ads { 0.85 } else { 0.0 },
        night_vision: if nvg { 1.0 } else { 0.0 },
        thermal_vision: if thermal { 1.0 } else { 0.0 },
    });
}

// ============================================================================
// Mode 1A: True Native 4K (3840x2160) Full HW-RT Weather Gunfight Capture
// ============================================================================

fn run_capture_4k_weather(out_dir: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(out_dir)?;

    let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))?;
    let info = adapter.get_info();

    let (w, h) = (3840u32, 2160u32);
    let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(w, h, &adapter, true))?;
    let mut world = setup_gunfight_scene(&mut r)?;
    world.sim.set_weather_mode(0); // Thunderstorm

    // 1. 4K Native Thunderstorm: First-Person Real AKM.glb Firing Down Rain-Slicked Courtyard
    let fps_eye = Vec3::new(-5.7, 1.46, -0.10);
    let fps_target = Vec3::new(4.8, 1.38, 0.10);
    let (fwd, right, up) = camera_basis(fps_eye, fps_target);
    for i in 0..36 {
        if i == 10 || i == 22 || i == 33 || i == 35 {
            let muzzle = fps_eye + fwd * 0.96 + right * 0.15 - up * 0.11;
            world.sim.fire_player_round(muzzle, fwd + Vec3::new(0.0, 0.01, 0.01));
        }
        if i == 34 || i == 35 {
            // Enemy Bravo tracer streaking right back down the courtyard toward Alpha!
            world.sim.ballistics.spawn_projectile(
                201,
                WeaponSpec::ak74m_rifle().projectile,
                Vec3::new(4.2, 1.38, 0.35),
                Vec3::new(-1.0, 0.01, -0.05),
                1.0,
            );
            world.sim.trigger_muzzle_vfx(Vec3::new(4.2, 1.38, 0.35), Vec3::NEG_X, false);
        }
        world.sim.step(1.0 / 30.0, fps_eye, false, &mut world.instances, true, fwd, right, up);
        let cam = Camera {
            eye: fps_eye.to_array(),
            target: fps_target.to_array(),
            up: [0.0, 1.0, 0.0],
            fovy_deg: 54.0,
            znear: 0.06,
            zfar: 180.0,
        };
        push_frame_vfx(&mut r, &world, false, false, false);
        r.set_temporal_scene(cam, &world.instances)?;
        r.frame();
    }
    let rgba1 = pollster::block_on(r.capture_rgba())?;
    save_rgba_png(&out_dir.join("01_4k_thunderstorm_fps_gunfight.png"), w, h, &rgba1)?;

    // 2. 4K Native Thunderstorm: Over-the-Shoulder Matte Tactical Operators + Timber Shelter + Burlap Sandbags + Campfire + Lightning!
    let cross_eye = Vec3::new(-5.1, 1.68, 0.35);
    let cross_target = Vec3::new(3.8, 1.32, -0.25);
    let (cfwd, cright, cup) = camera_basis(cross_eye, cross_target);
    r.reset_temporal_history();
    for i in 0..22 {
        if i >= 16 {
            world.sim.lightning_boost = 0.85;
        }
        if i == 20 || i == 21 {
            // Live crossfire tracers mid-air across the rain-slicked courtyard!
            world.sim.ballistics.spawn_projectile(102, WeaponSpec::ak74m_rifle().projectile, Vec3::new(-3.2, 1.38, 0.9), Vec3::new(1.0, 0.01, -0.08), 1.0);
            world.sim.ballistics.spawn_projectile(201, WeaponSpec::ak74m_rifle().projectile, Vec3::new(4.2, 1.35, -0.3), Vec3::new(-1.0, 0.02, 0.08), 1.0);
            world.sim.trigger_muzzle_vfx(Vec3::new(4.2, 1.35, -0.3), Vec3::NEG_X, false);
        }
        world.sim.step(1.0 / 30.0, cross_eye, false, &mut world.instances, false, cfwd, cright, cup);
        let cam = Camera {
            eye: cross_eye.to_array(),
            target: cross_target.to_array(),
            up: [0.0, 1.0, 0.0],
            fovy_deg: 54.0,
            znear: 0.1,
            zfar: 180.0,
        };
        push_frame_vfx(&mut r, &world, false, false, false);
        r.set_temporal_scene(cam, &world.instances)?;
        r.frame();
    }
    let rgba2 = pollster::block_on(r.capture_rgba())?;
    save_rgba_png(&out_dir.join("02_4k_thunderstorm_crossfire_lightning.png"), w, h, &rgba2)?;

    // 3. 4K Native Thunderstorm: Frag Grenade Fireball Reflected in Wet Marble Puddles!
    world.sim.lightning_boost = 0.0;
    world.sim.detonate_grenade(Vec3::new(2.2, 0.12, -0.2));
    let gren_eye = Vec3::new(-6.1, 2.15, 1.05);
    let gren_target = Vec3::new(2.6, 1.25, -0.2);
    let (gfwd, gright, gup) = camera_basis(gren_eye, gren_target);
    r.reset_temporal_history();
    for _ in 0..10 {
        world.sim.step(1.0 / 60.0, gren_eye, false, &mut world.instances, false, gfwd, gright, gup);
        let cam = Camera {
            eye: gren_eye.to_array(),
            target: gren_target.to_array(),
            up: [0.0, 1.0, 0.0],
            fovy_deg: 56.0,
            znear: 0.1,
            zfar: 180.0,
        };
        push_frame_vfx(&mut r, &world, false, false, false);
        r.set_temporal_scene(cam, &world.instances)?;
        r.frame();
    }
    let rgba3 = pollster::block_on(r.capture_rgba())?;
    save_rgba_png(&out_dir.join("03_4k_thunderstorm_grenade_rain.png"), w, h, &rgba3)?;

    // 4. 4K Native Howling Blizzard: Real PBR Soldiers Trading Fire in Freezing Snowstorm!
    world.sim.set_weather_mode(1);
    r.reset_temporal_history();
    for i in 0..22 {
        if i == 14 || i == 19 {
            let muzzle = fps_eye + fwd * 0.96 + right * 0.15 - up * 0.11;
            world.sim.fire_player_round(muzzle, fwd);
        }
        world.sim.step(1.0 / 30.0, cross_eye, false, &mut world.instances, false, cfwd, cright, cup);
        let cam = Camera {
            eye: cross_eye.to_array(),
            target: cross_target.to_array(),
            up: [0.0, 1.0, 0.0],
            fovy_deg: 54.0,
            znear: 0.1,
            zfar: 180.0,
        };
        push_frame_vfx(&mut r, &world, false, false, false);
        r.set_temporal_scene(cam, &world.instances)?;
        r.frame();
    }
    let rgba4 = pollster::block_on(r.capture_rgba())?;
    save_rgba_png(&out_dir.join("04_4k_blizzard_gunfight.png"), w, h, &rgba4)?;

    world.sim.set_weather_mode(0);
    let samples = r.profile_gpu_frames(24, |_, _, _| Ok(()))?;
    let mut totals: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
    totals.sort_by(|a, b| a.total_cmp(b));
    let p50_4k = totals[totals.len() / 2];
    let p95_4k = totals[((totals.len() - 1) as f64 * 0.95).round() as usize];

    println!(
        "{}",
        json!({
            "adapter": info.name,
            "backend": format!("{:?}", info.backend),
            "resolution": [w, h],
            "total_triangles": world.total_triangles,
            "dx12_4k_weather_gunfight_p50_ms": p50_4k,
            "dx12_4k_weather_gunfight_p95_ms": p95_4k,
            "dx12_4k_weather_gunfight_fps": if p50_4k > 0.0 { 1000.0 / p50_4k } else { 0.0 },
            "total_shots_fired": world.sim.total_shots_fired,
            "total_ballistic_impacts": world.sim.total_impacts,
            "keyframes_4k": [
                out_dir.join("01_4k_thunderstorm_fps_gunfight.png").display().to_string(),
                out_dir.join("02_4k_thunderstorm_crossfire_lightning.png").display().to_string(),
                out_dir.join("03_4k_thunderstorm_grenade_rain.png").display().to_string(),
                out_dir.join("04_4k_blizzard_gunfight.png").display().to_string(),
            ]
        })
    );
    Ok(())
}

// ============================================================================
// Mode 1B: 72-Frame 720p Animated Live Combat Clip Capture
// ============================================================================

fn run_capture_showcase(out_dir: &Path) -> Result<(), Box<dyn Error>> {
    let frames_dir = out_dir.join("frames");
    fs::create_dir_all(&frames_dir)?;

    let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))?;

    let mut r720 = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(1280, 720, &adapter, true))?;
    let mut w720 = setup_gunfight_scene(&mut r720)?;
    w720.sim.set_weather_mode(0);
    for f in 0..72u32 {
        let t = f as f32 / 24.0;
        let eye = Vec3::new(-5.4 + (t * 0.55).sin() * 0.8, 1.65 + (t * 0.8).sin() * 0.08, 0.95 - t * 0.30);
        let target = Vec3::new(3.8, 1.38, -0.15 + (t * 0.5).cos() * 0.30);
        let (bfwd, bright, bup) = camera_basis(eye, target);
        if f == 24 {
            w720.sim.throw_grenade(Vec3::new(-4.3, 1.5, 1.1), Vec3::new(2.4, 0.1, -0.2));
        }
        if f == 14 || f == 56 {
            w720.sim.lightning_boost = 0.9;
        }
        w720.sim.step(1.0 / 24.0, eye, false, &mut w720.instances, false, bfwd, bright, bup);
        let shake = w720.sim.camera_shake;
        let cam = Camera {
            eye: [
                eye.x + (t * 47.0).sin() * shake * 0.22,
                eye.y + (t * 53.0).cos() * shake * 0.22,
                eye.z,
            ],
            target: target.to_array(),
            up: [0.0, 1.0, 0.0],
            fovy_deg: 54.0,
            znear: 0.1,
            zfar: 180.0,
        };
        push_frame_vfx(&mut r720, &w720, false, false, false);
        r720.set_temporal_scene(cam, &w720.instances)?;
        r720.frame();
        let px = pollster::block_on(r720.capture_rgba())?;
        save_rgba_png(&frames_dir.join(format!("frame_{f:03}.png")), 1280, 720, &px)?;
    }
    println!("{}", json!({ "clip_frames": 72, "frames_dir": frames_dir.display().to_string() }));
    Ok(())
}

// ============================================================================
// Mode 2: Live Interactive DX12 Desktop Window (Windows Win32 + DXR 1.1)
// ============================================================================

#[cfg(windows)]
mod win_live {
    use super::*;
    use std::num::NonZeroIsize;
    use wgpu::rwh::{RawDisplayHandle, RawWindowHandle, Win32WindowHandle, WindowsDisplayHandle};
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON, VK_SPACE};
    use windows::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRect, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GetClientRect, GetForegroundWindow, LoadCursorW, PeekMessageW, PostQuitMessage,
        RegisterClassW, SetForegroundWindow, ShowWindow, TranslateMessage, CW_USEDEFAULT,
        IDC_ARROW, MSG, PM_REMOVE, SW_SHOW, WINDOW_EX_STYLE, WM_CLOSE, WM_QUIT, WNDCLASSW,
        WS_CAPTION, WS_MINIMIZEBOX, WS_SYSMENU,
    };

    struct Win32Window(HWND, HINSTANCE);

    impl Win32Window {
        fn open(extent: [u32; 2], title: PCWSTR) -> Result<Self, Box<dyn Error>> {
            let class_name = w!("AetherRealPbrGunfightWindow");
            let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None)? }.into();
            let wnd = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinstance,
                lpszClassName: class_name,
                hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
                ..Default::default()
            };
            unsafe { RegisterClassW(&wnd); }
            let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
            let mut rect = RECT { left: 0, top: 0, right: extent[0] as i32, bottom: extent[1] as i32 };
            unsafe { AdjustWindowRect(&mut rect, style, false)? };
            let hwnd = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    class_name,
                    title,
                    style,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    None,
                    None,
                    Some(hinstance),
                    None,
                )?
            };
            Ok(Self(hwnd, hinstance))
        }

        fn size(&self) -> Result<(u32, u32), Box<dyn Error>> {
            let mut r = RECT::default();
            unsafe { GetClientRect(self.0, &mut r)? };
            Ok(((r.right - r.left).max(1) as u32, (r.bottom - r.top).max(1) as u32))
        }

        fn show(&self) {
            unsafe {
                let _ = ShowWindow(self.0, SW_SHOW);
                let _ = SetForegroundWindow(self.0);
            }
        }

        fn focused(&self) -> bool {
            unsafe { GetForegroundWindow() == self.0 }
        }

        fn key_down(&self, vk: i32) -> bool {
            self.focused() && unsafe { GetAsyncKeyState(vk) } < 0
        }

        fn surface<'a>(&'a self, instance: &wgpu::Instance) -> Result<wgpu::Surface<'a>, wgpu::CreateSurfaceError> {
            let mut handle = Win32WindowHandle::new(NonZeroIsize::new(self.0 .0 as isize).unwrap());
            handle.hinstance = NonZeroIsize::new(self.1 .0 as isize);
            unsafe {
                instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_window_handle: RawWindowHandle::Win32(handle),
                    raw_display_handle: Some(RawDisplayHandle::Windows(WindowsDisplayHandle::new())),
                })
            }
        }
    }

    impl Drop for Win32Window {
        fn drop(&mut self) {
            unsafe { let _ = DestroyWindow(self.0); }
        }
    }

    unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_CLOSE {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }

    fn pump_quit() -> bool {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return true;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        false
    }

    pub fn run_window(extent: [u32; 2], max_frames: Option<u32>) -> Result<(), Box<dyn Error>> {
        let window = Win32Window::open(
            extent,
            w!("Aether Engine | 4K DX12 HW-RT Weather Gunfight (Real PBR Soldiers & AKM/M40A1) — SPACE: Fire | Q: ADS | G: Grenade | V: Weather | L: Lightning | N/T: NVG/Thermal | C: Cam"),
        )?;
        let (width, height) = window.size()?;
        let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
        let surface = window.surface(&instance)?;
        let mut surf = pollster::block_on(SurfaceRenderer::open_pbr_taa(
            &instance, surface, width, height, true,
        ))?;
        let mut world = setup_gunfight_scene(surf.renderer_mut())?;
        window.show();

        let mut cam_mode: u8 = 0;
        let mut nvg = false;
        let mut thermal = false;
        let mut prev_c = false;
        let mut prev_n = false;
        let mut prev_t = false;
        let mut prev_g = false;
        let mut prev_r = false;
        let mut prev_v = false;
        let mut prev_l = false;

        let mut player_eye = Vec3::new(-5.7, 1.46, -0.10);
        let mut yaw = std::f32::consts::FRAC_PI_2;
        let mut pitch: f32 = -0.02;
        let mut last = Instant::now();
        let started = Instant::now();
        let mut presented = 0u64;
        let mut auto_grenade_timer = 4.5_f32;

        while max_frames.is_none_or(|n| presented < u64::from(n)) {
            if pump_quit() || window.key_down(i32::from(VK_ESCAPE.0)) {
                break;
            }
            let now = Instant::now();
            let raw_dt = now.duration_since(last).as_secs_f32().clamp(0.001, 0.05);
            last = now;

            let c_dn = window.key_down(i32::from(b'C'));
            if c_dn && !prev_c {
                cam_mode = (cam_mode + 1) % 4;
                surf.reset_temporal_history();
            }
            prev_c = c_dn;

            let n_dn = window.key_down(i32::from(b'N'));
            if n_dn && !prev_n {
                nvg = !nvg;
                if nvg { thermal = false; }
            }
            prev_n = n_dn;

            let t_dn = window.key_down(i32::from(b'T'));
            if t_dn && !prev_t {
                thermal = !thermal;
                if thermal { nvg = false; }
            }
            prev_t = t_dn;

            let r_dn = window.key_down(i32::from(b'R'));
            if r_dn && !prev_r {
                world.sim.player_weapon.start_reload();
            }
            prev_r = r_dn;

            let v_dn = window.key_down(i32::from(b'V'));
            if v_dn && !prev_v {
                let next_mode = (world.sim.weather_mode + 1) % 3;
                world.sim.set_weather_mode(next_mode);
            }
            prev_v = v_dn;

            let l_dn = window.key_down(i32::from(b'L'));
            if l_dn && !prev_l {
                world.sim.lightning_boost = 1.0;
            }
            prev_l = l_dn;

            let look_spd = 1.8 * raw_dt;
            if window.key_down(0x25) { yaw -= look_spd; }
            if window.key_down(0x27) { yaw += look_spd; }
            if window.key_down(0x26) { pitch = (pitch + look_spd * 0.7).clamp(-0.65, 0.65); }
            if window.key_down(0x28) { pitch = (pitch - look_spd * 0.7).clamp(-0.65, 0.65); }

            let fwd = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), -yaw.cos() * pitch.cos()).normalize();
            let right = fwd.cross(Vec3::Y).normalize();
            let move_spd = 3.8 * raw_dt;
            if window.key_down(i32::from(b'W')) { player_eye += Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero() * move_spd; }
            if window.key_down(i32::from(b'S')) { player_eye -= Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero() * move_spd; }
            if window.key_down(i32::from(b'D')) { player_eye += right * move_spd; }
            if window.key_down(i32::from(b'A')) { player_eye -= right * move_spd; }
            player_eye.x = player_eye.x.clamp(-10.0, 10.0);
            player_eye.z = player_eye.z.clamp(-2.0, 2.0);

            let ads = window.key_down(i32::from(b'Q')) || window.key_down(i32::from(VK_RBUTTON.0));
            let fire = window.key_down(i32::from(VK_SPACE.0)) || window.key_down(i32::from(VK_LBUTTON.0));
            let g_dn = window.key_down(i32::from(b'G'));
            if g_dn && !prev_g {
                world.sim.throw_grenade(player_eye + fwd * 0.8, Vec3::new(3.2, 0.1, 0.0));
            }
            prev_g = g_dn;

            auto_grenade_timer -= raw_dt;
            if auto_grenade_timer <= 0.0 && !world.sim.grenade.active {
                auto_grenade_timer = 7.5;
                world.sim.throw_grenade(Vec3::new(-4.3, 1.5, 1.1), Vec3::new(2.4, 0.1, -0.2));
            }

            let dt = if cam_mode == 3 { raw_dt * 0.25 } else { raw_dt };
            let (cam_eye, cam_target, show_vm) = match cam_mode {
                0 => {
                    let recoil_p = world.sim.player_weapon.recoil.rot[0];
                    (player_eye, player_eye + fwd * 12.0 + Vec3::new(0.0, recoil_p * 3.5, 0.0), true)
                }
                1 => {
                    let t = world.sim.time_s;
                    (Vec3::new(-5.2 + (t * 0.45).sin() * 0.9, 1.72, 0.35), Vec3::new(4.0, 1.38, -0.15), false)
                }
                2 => {
                    let a = world.sim.time_s * 0.35;
                    (Vec3::new(a.cos() * 7.2, 2.6 + (a * 1.5).sin() * 0.4, a.sin() * 1.25), Vec3::new(0.5, 1.3, 0.0), false)
                }
                _ => (Vec3::new(-2.8, 1.52, 1.05), Vec3::new(3.8, 1.38, -0.15), false),
            };

            let (cfwd, cright, cup) = camera_basis(cam_eye, cam_target);
            if fire && show_vm {
                let muzzle = cam_eye + cfwd * 0.96 + cright * 0.15 - cup * 0.11;
                world.sim.fire_player_round(muzzle, cfwd);
            }

            world.sim.step(dt, cam_eye, ads, &mut world.instances, show_vm, cfwd, cright, cup);
            let shake = world.sim.camera_shake;
            let t = world.sim.time_s;
            let cam = Camera {
                eye: [
                    cam_eye.x + (t * 47.0).sin() * shake * 0.20,
                    cam_eye.y + (t * 53.0).cos() * shake * 0.20,
                    cam_eye.z,
                ],
                target: cam_target.to_array(),
                up: [0.0, 1.0, 0.0],
                fovy_deg: if ads && show_vm { 32.0 } else { 54.0 },
                znear: 0.06,
                zfar: 180.0,
            };
            push_frame_vfx(surf.renderer_mut(), &world, nvg, thermal, ads && show_vm);
            surf.set_temporal_scene(cam, &world.instances)?;
            if surf.present()? {
                presented += 1;
            } else {
                std::thread::sleep(Duration::from_millis(8));
            }
        }
        surf.wait_idle(Duration::from_secs(3))?;
        let elapsed = started.elapsed().as_secs_f64();
        println!(
            "{}",
            json!({
                "mode": "window",
                "adapter": surf.adapter_info().name,
                "backend": format!("{:?}", surf.adapter_info().backend),
                "extent": [width, height],
                "total_triangles": world.total_triangles,
                "presented_frames": presented,
                "avg_fps": if elapsed > 0.0 { presented as f64 / elapsed } else { 0.0 },
                "shots_fired": world.sim.total_shots_fired,
                "impacts": world.sim.total_impacts,
            })
        );
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().collect();
    let mut capture_showcase = false;
    let mut capture_4k_weather = false;
    let mut out_dir: Option<PathBuf> = None;
    let mut extent = [1280u32, 720u32];
    let mut max_frames: Option<u32> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--capture-showcase" => {
                capture_showcase = true;
                i += 1;
            }
            "--capture-4k-weather" => {
                capture_4k_weather = true;
                i += 1;
            }
            "--1080p" => {
                extent = [1920, 1080];
                i += 1;
            }
            "--4k" => {
                extent = [3840, 2160];
                i += 1;
            }
            "--out-dir" if i + 1 < args.len() => {
                out_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--frames" if i + 1 < args.len() => {
                max_frames = Some(args[i + 1].parse()?);
                i += 2;
            }
            _ => i += 1,
        }
    }

    if capture_4k_weather {
        let dir = out_dir.unwrap_or_else(|| {
            PathBuf::from(r"C:\Users\mikes\Projects\AetherEngine\evidence\gunfight-4k-weather")
        });
        run_capture_4k_weather(&dir)
    } else if capture_showcase {
        let dir = out_dir.unwrap_or_else(|| {
            PathBuf::from(r"C:\Users\mikes\Projects\AetherEngine\evidence\gunfight-showcase")
        });
        run_capture_showcase(&dir)
    } else {
        #[cfg(windows)]
        {
            win_live::run_window(extent, max_frames)
        }
        #[cfg(not(windows))]
        {
            let _ = (extent, max_frames);
            Err("Live interactive window requires Windows; pass --capture-4k-weather on non-Windows.".into())
        }
    }
}
