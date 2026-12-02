//! Photorealistic Real-Time DX12 Hardware-Ray-Traced Courtyard Gunfight Demo.
//!
//! Powered live by:
//! - 262,267-triangle PBR Khronos Sponza Courtyard + `Courtyard.hdr` IBL
//! - `aether_core::shooter` (`BallisticSim`, `WeaponInstance`, `RecoilSpring`,
//!   `TacticalSquadAi`, `HitRegTimeline`) + `WindField3D`
//! - `aether_render` DX12 DXR 1.1 Hardware RT Shadows, Half-Res Infinite-Bounce RT-GI,
//!   SVGF + TAA, 64 Projected Bullet Decals, Volumetric Gunsmoke, HDR Bloom, ACES Filmic,
//!   and Tactical Optics Post (Damage Vignette, Scope Zoom, NVG, FLIR Thermal).
//!
//! Usage:
//!   gunfight_demo                        # Launch live interactive DX12 HW-RT window (1280x720)
//!   gunfight_demo --1080p                # Launch live interactive DX12 HW-RT window (1920x1080)
//!   gunfight_demo --frames 45            # Windowed smoke test presenting N live frames
//!   gunfight_demo --capture-showcase     # Render 4x 1080p keyframes + 72x 720p clip frames

use aether_core::{
    BallisticCollider, BallisticSim, HitRegTimeline, PlayerSnapshot, SurfaceMaterial,
    TacticalSquadAi, WeaponAttachments, WeaponInstance, WeaponSpec, WeatherPreset, WeatherSystem,
    WindField3D,
};
use aether_host::asset_import::{import_asset, ChannelConvention, ImportOptions};
use aether_render::{
    preferred_instance_descriptor, Camera, CinematicPostConfig, ClearColor, HdrEnvironment,
    IndexedMaterial, IndexedMesh, Light, LocalFogVolume, MeshInstance, ParticleGpu, PbrTextureSet,
    PointLight, ProjectedDecal, Renderer, RgbaMap, SurfaceRenderer, TangentNormalMap,
    TemporalInstance, ToneMap, Vertex, VolumetricCloudsConfig, MAX_PROJECTED_DECALS,
};
use glam::Vec3;
use image::{codecs::hdr::HdrDecoder, ColorType, ImageDecoder};
use serde_json::json;
use std::collections::VecDeque;
use std::error::Error;
use std::fs;
use std::io::{BufWriter, Cursor};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// ============================================================================
// Procedural Smooth Combat Mesh Builders
// ============================================================================

struct MeshBuilder {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
        }
    }

    fn finish(self, emission: [f32; 3]) -> IndexedMesh {
        IndexedMesh {
            vertices: self.vertices,
            indices: self.indices,
            emission,
        }
    }

    fn add_box(&mut self, center: Vec3, size: Vec3) {
        let h = size * 0.5;
        let faces: [([f32; 3], [Vec3; 4]); 6] = [
            ([0.0, 0.0, 1.0], [
                Vec3::new(-h.x, -h.y, h.z),
                Vec3::new(h.x, -h.y, h.z),
                Vec3::new(h.x, h.y, h.z),
                Vec3::new(-h.x, h.y, h.z),
            ]),
            ([0.0, 0.0, -1.0], [
                Vec3::new(h.x, -h.y, -h.z),
                Vec3::new(-h.x, -h.y, -h.z),
                Vec3::new(-h.x, h.y, -h.z),
                Vec3::new(h.x, h.y, -h.z),
            ]),
            ([1.0, 0.0, 0.0], [
                Vec3::new(h.x, -h.y, h.z),
                Vec3::new(h.x, -h.y, -h.z),
                Vec3::new(h.x, h.y, -h.z),
                Vec3::new(h.x, h.y, h.z),
            ]),
            ([-1.0, 0.0, 0.0], [
                Vec3::new(-h.x, -h.y, -h.z),
                Vec3::new(-h.x, -h.y, h.z),
                Vec3::new(-h.x, h.y, h.z),
                Vec3::new(-h.x, h.y, -h.z),
            ]),
            ([0.0, 1.0, 0.0], [
                Vec3::new(-h.x, h.y, h.z),
                Vec3::new(h.x, h.y, h.z),
                Vec3::new(h.x, h.y, -h.z),
                Vec3::new(-h.x, h.y, -h.z),
            ]),
            ([0.0, -1.0, 0.0], [
                Vec3::new(-h.x, -h.y, -h.z),
                Vec3::new(h.x, -h.y, -h.z),
                Vec3::new(h.x, -h.y, h.z),
                Vec3::new(-h.x, -h.y, h.z),
            ]),
        ];
        for (n, quad) in faces {
            let base = self.vertices.len() as u32;
            for p in quad {
                self.vertices.push(Vertex {
                    position: (center + p).to_array(),
                    normal: n,
                });
            }
            self.indices
                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }

    fn add_sphere(&mut self, center: Vec3, rx: f32, ry: f32, rz: f32, segs: u32, rings: u32) {
        let base = self.vertices.len() as u32;
        for r in 0..=rings {
            let v = r as f32 / rings as f32;
            let phi = v * std::f32::consts::PI;
            let sp = phi.sin();
            let cp = phi.cos();
            for s in 0..=segs {
                let u = s as f32 / segs as f32;
                let theta = u * std::f32::consts::TAU;
                let nx = sp * theta.cos();
                let ny = cp;
                let nz = sp * theta.sin();
                let n = Vec3::new(nx / rx.max(1e-4), ny / ry.max(1e-4), nz / rz.max(1e-4))
                    .normalize_or_zero();
                self.vertices.push(Vertex {
                    position: [center.x + nx * rx, center.y + ny * ry, center.z + nz * rz],
                    normal: n.to_array(),
                });
            }
        }
        let stride = segs + 1;
        for r in 0..rings {
            for s in 0..segs {
                let a = base + r * stride + s;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                self.indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
    }

    /// Smooth cylinder along arbitrary segment `a -> b`.
    fn add_limb(&mut self, a: Vec3, b: Vec3, r_a: f32, r_b: f32, segs: u32) {
        let axis = b - a;
        let len = axis.length();
        if len < 1.0e-4 {
            return;
        }
        let dir = axis / len;
        let ref_up = if dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        let u = dir.cross(ref_up).normalize();
        let v = dir.cross(u).normalize();

        let base = self.vertices.len() as u32;
        for s in 0..=segs {
            let ang = (s as f32 / segs as f32) * std::f32::consts::TAU;
            let radial = u * ang.cos() + v * ang.sin();
            self.vertices.push(Vertex {
                position: (a + radial * r_a).to_array(),
                normal: radial.to_array(),
            });
            self.vertices.push(Vertex {
                position: (b + radial * r_b).to_array(),
                normal: radial.to_array(),
            });
        }
        for s in 0..segs {
            let i0 = base + s * 2;
            let i1 = i0 + 1;
            let i2 = i0 + 2;
            let i3 = i0 + 3;
            self.indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }
}

/// Build a chamfered concrete Jersey barrier (oriented along Z, ~2.2m long, 1.05m high).
fn make_jersey_barrier_mesh() -> IndexedMesh {
    let mut b = MeshBuilder::new();
    // Wide concrete base foot
    b.add_box(Vec3::new(0.0, 0.14, 0.0), Vec3::new(0.68, 0.28, 2.20));
    // Tapered mid section
    b.add_box(Vec3::new(0.0, 0.44, 0.0), Vec3::new(0.46, 0.34, 2.16));
    // Narrow upper ballistic wall
    b.add_box(Vec3::new(0.0, 0.82, 0.0), Vec3::new(0.28, 0.44, 2.12));
    b.finish([0.0; 3])
}

/// Build a stacked burlap sandbag bunker wall (~2.0m wide, 1.0m high).
fn make_sandbag_bunker_mesh() -> IndexedMesh {
    let mut b = MeshBuilder::new();
    for row in 0..4 {
        let y = 0.12 + row as f32 * 0.22;
        let count = if row % 2 == 0 { 4 } else { 3 };
        let start_z = -(count as f32 - 1.0) * 0.26;
        for c in 0..count {
            let z = start_z + c as f32 * 0.52;
            b.add_sphere(Vec3::new(0.0, y, z), 0.24, 0.13, 0.28, 10, 6);
        }
    }
    b.finish([0.0; 3])
}

/// Build a detailed military steel ammo crate with lid lip & corner ribs.
fn make_ammo_crate_mesh() -> IndexedMesh {
    let mut b = MeshBuilder::new();
    b.add_box(Vec3::new(0.0, 0.38, 0.0), Vec3::new(1.10, 0.72, 0.78));
    b.add_box(Vec3::new(0.0, 0.76, 0.0), Vec3::new(1.16, 0.08, 0.84));
    b.add_box(Vec3::new(0.0, 0.38, 0.40), Vec3::new(0.85, 0.08, 0.04));
    b.add_box(Vec3::new(0.0, 0.38, -0.40), Vec3::new(0.85, 0.08, 0.04));
    b.finish([0.0; 3])
}

/// Build a 3-material articulated tactical operator facing +Z in local space.
/// Returns `(gear_mesh, weapon_and_helmet_mesh, skin_and_visor_mesh)`.
fn make_tactical_operator_meshes(crouching: bool) -> (IndexedMesh, IndexedMesh, IndexedMesh) {
    let mut gear = MeshBuilder::new();
    let mut metal = MeshBuilder::new();
    let mut skin = MeshBuilder::new();

    let y_off = if crouching { -0.34 } else { 0.0 };

    // Legs & combat boots
    if crouching {
        // Left knee bent forward, right knee down
        gear.add_limb(Vec3::new(-0.14, 0.62, -0.02), Vec3::new(-0.15, 0.46, 0.28), 0.105, 0.088, 10);
        gear.add_limb(Vec3::new(-0.15, 0.46, 0.28), Vec3::new(-0.15, 0.08, 0.22), 0.085, 0.072, 10);
        gear.add_limb(Vec3::new(0.14, 0.62, -0.04), Vec3::new(0.16, 0.14, -0.08), 0.105, 0.085, 10);
        gear.add_limb(Vec3::new(0.16, 0.14, -0.08), Vec3::new(0.16, 0.09, -0.42), 0.082, 0.070, 10);
        metal.add_box(Vec3::new(-0.15, 0.06, 0.27), Vec3::new(0.12, 0.11, 0.26));
        metal.add_box(Vec3::new(0.16, 0.06, -0.44), Vec3::new(0.12, 0.11, 0.24));
    } else {
        // Wide tactical combat stance
        gear.add_limb(Vec3::new(-0.14, 0.90, 0.0), Vec3::new(-0.16, 0.48, 0.12), 0.105, 0.086, 10);
        gear.add_limb(Vec3::new(-0.16, 0.48, 0.12), Vec3::new(-0.16, 0.08, 0.16), 0.084, 0.070, 10);
        gear.add_limb(Vec3::new(0.14, 0.90, 0.0), Vec3::new(0.18, 0.48, -0.10), 0.105, 0.086, 10);
        gear.add_limb(Vec3::new(0.18, 0.48, -0.10), Vec3::new(0.18, 0.08, -0.18), 0.084, 0.070, 10);
        // Knee pads
        metal.add_sphere(Vec3::new(-0.16, 0.48, 0.19), 0.065, 0.075, 0.045, 8, 6);
        metal.add_sphere(Vec3::new(0.18, 0.48, -0.03), 0.065, 0.075, 0.045, 8, 6);
        // Combat boots
        metal.add_box(Vec3::new(-0.16, 0.06, 0.21), Vec3::new(0.12, 0.12, 0.28));
        metal.add_box(Vec3::new(0.18, 0.06, -0.13), Vec3::new(0.12, 0.12, 0.28));
    }

    // Pelvis + Torso + Tactical Plate Carrier Vest
    gear.add_sphere(Vec3::new(0.0, 0.94 + y_off, 0.0), 0.20, 0.14, 0.14, 12, 8);
    gear.add_box(Vec3::new(0.0, 1.24 + y_off, 0.0), Vec3::new(0.38, 0.46, 0.24));
    // Front ballistic plate + 3 M4 magazine pouches
    gear.add_box(Vec3::new(0.0, 1.24 + y_off, 0.13), Vec3::new(0.30, 0.34, 0.06));
    for m in -1..=1 {
        metal.add_box(Vec3::new(m as f32 * 0.085, 1.15 + y_off, 0.175), Vec3::new(0.062, 0.13, 0.045));
    }
    // Tactical backpack / hydration pack on back
    gear.add_box(Vec3::new(0.0, 1.26 + y_off, -0.17), Vec3::new(0.28, 0.36, 0.13));

    // Shoulders & Arms aiming rifle forward (+Z)
    let sh_l = Vec3::new(-0.23, 1.40 + y_off, 0.02);
    let el_l = Vec3::new(-0.20, 1.18 + y_off, 0.28);
    let ha_l = Vec3::new(0.02, 1.32 + y_off, 0.56);
    gear.add_sphere(sh_l, 0.09, 0.09, 0.09, 8, 6);
    gear.add_limb(sh_l, el_l, 0.072, 0.062, 8);
    gear.add_limb(el_l, ha_l, 0.060, 0.050, 8);

    let sh_r = Vec3::new(0.23, 1.40 + y_off, 0.00);
    let el_r = Vec3::new(0.26, 1.19 + y_off, 0.16);
    let ha_r = Vec3::new(0.11, 1.30 + y_off, 0.30);
    gear.add_sphere(sh_r, 0.09, 0.09, 0.09, 8, 6);
    gear.add_limb(sh_r, el_r, 0.072, 0.062, 8);
    gear.add_limb(el_r, ha_r, 0.060, 0.050, 8);

    // Gloved hands + Head/Neck
    skin.add_sphere(ha_l, 0.048, 0.045, 0.055, 8, 6);
    skin.add_sphere(ha_r, 0.048, 0.045, 0.055, 8, 6);
    skin.add_limb(Vec3::new(0.0, 1.46 + y_off, 0.02), Vec3::new(0.0, 1.56 + y_off, 0.04), 0.065, 0.062, 8);
    skin.add_sphere(Vec3::new(0.0, 1.63 + y_off, 0.05), 0.105, 0.125, 0.115, 12, 8);

    // Ops-Core FAST Ballistic Helmet + NVG Mount + Tactical Goggles
    metal.add_sphere(Vec3::new(0.0, 1.68 + y_off, 0.04), 0.125, 0.115, 0.135, 12, 8);
    metal.add_box(Vec3::new(0.0, 1.71 + y_off, 0.165), Vec3::new(0.055, 0.055, 0.045));
    // Tactical eyepro visor
    metal.add_box(Vec3::new(0.0, 1.63 + y_off, 0.145), Vec3::new(0.14, 0.048, 0.035));

    // Detailed M4A1 Tactical Rifle held at shoulder level (pointing +Z, muzzle at z = +0.96)
    let ry = 1.35 + y_off;
    let rx = 0.08;
    // Buttstock into right shoulder
    metal.add_box(Vec3::new(rx + 0.04, ry - 0.02, 0.06), Vec3::new(0.045, 0.11, 0.24));
    // Upper & lower receiver
    metal.add_box(Vec3::new(rx, ry, 0.28), Vec3::new(0.052, 0.095, 0.24));
    // Curved 30-rd PMAG magazine
    metal.add_box(Vec3::new(rx, ry - 0.12, 0.34), Vec3::new(0.032, 0.17, 0.068));
    // Picatinny rail handguard
    metal.add_box(Vec3::new(rx - 0.01, ry + 0.005, 0.56), Vec3::new(0.054, 0.064, 0.34));
    // Fluted barrel + suppressor/flash-hider extending to z = 0.96
    metal.add_limb(
        Vec3::new(rx - 0.01, ry + 0.008, 0.70),
        Vec3::new(rx - 0.01, ry + 0.008, 0.96),
        0.018,
        0.018,
        10,
    );
    // Holographic EOTech optic on top rail
    metal.add_box(Vec3::new(rx, ry + 0.075, 0.29), Vec3::new(0.048, 0.060, 0.095));

    (
        gear.finish([0.0; 3]),
        metal.finish([0.0; 3]),
        skin.finish([0.0; 3]),
    )
}

/// Build a high-detail First-Person M4A1 SOPMOD Viewmodel (local space facing +Z).
/// Returns `(gunmetal_body_mesh, glowing_holo_reticle_mesh)`.
fn make_fps_viewmodel_meshes() -> (IndexedMesh, IndexedMesh) {
    let mut gun = MeshBuilder::new();
    let mut reticle = MeshBuilder::new();

    // Upper/lower receiver
    gun.add_box(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.055, 0.095, 0.28));
    // Buffer tube / buttstock rear
    gun.add_limb(Vec3::new(0.0, 0.015, -0.12), Vec3::new(0.0, 0.015, -0.34), 0.024, 0.024, 12);
    // Quad-rail M-LOK handguard
    gun.add_box(Vec3::new(0.0, 0.01, 0.30), Vec3::new(0.058, 0.068, 0.34));
    // Top Picatinny rail ribs
    for i in 0..8 {
        gun.add_box(Vec3::new(0.0, 0.048, -0.08 + i as f32 * 0.07), Vec3::new(0.026, 0.012, 0.032));
    }
    // Barrel + tactical suppressor
    gun.add_limb(Vec3::new(0.0, 0.012, 0.45), Vec3::new(0.0, 0.012, 0.68), 0.014, 0.014, 12);
    gun.add_limb(Vec3::new(0.0, 0.012, 0.64), Vec3::new(0.0, 0.012, 0.78), 0.024, 0.024, 14);
    // PEQ-15 tactical laser box mounted on top-right rail
    gun.add_box(Vec3::new(0.024, 0.056, 0.36), Vec3::new(0.042, 0.030, 0.11));
    // EOTech holographic sight open hood (left wall, right wall, top arch, base)
    gun.add_box(Vec3::new(0.0, 0.062, 0.02), Vec3::new(0.056, 0.024, 0.095));
    gun.add_box(Vec3::new(-0.026, 0.098, 0.02), Vec3::new(0.008, 0.055, 0.075));
    gun.add_box(Vec3::new(0.026, 0.098, 0.02), Vec3::new(0.008, 0.055, 0.075));
    gun.add_box(Vec3::new(0.0, 0.124, 0.02), Vec3::new(0.058, 0.008, 0.075));
    // Angled foregrip & magazine
    gun.add_box(Vec3::new(0.0, -0.10, 0.08), Vec3::new(0.032, 0.15, 0.068));
    gun.add_box(Vec3::new(0.0, -0.042, 0.30), Vec3::new(0.036, 0.042, 0.11));

    // Glowing holographic crimson reticle dot inside optic hood
    reticle.add_sphere(Vec3::new(0.0, 0.098, 0.03), 0.0032, 0.0032, 0.0032, 8, 6);

    (gun.finish([0.0; 3]), reticle.finish([18.0, 0.8, 0.4]))
}

fn make_grenade_mesh() -> IndexedMesh {
    let mut b = MeshBuilder::new();
    b.add_sphere(Vec3::ZERO, 0.045, 0.060, 0.045, 10, 8);
    b.add_box(Vec3::new(0.0, 0.065, 0.0), Vec3::new(0.03, 0.025, 0.03));
    b.finish([0.0; 3])
}

// ============================================================================
// Live Physics-Driven Gunfight Simulation State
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
    /// Indices into `instances` for `[gear, metal, skin]`
    inst_indices: [usize; 3],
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
    smoke_plumes: Vec<(Vec3, f32, f32)>, // (pos, radius, age)
    grenade: FragGrenade,
    camera_shake: f32,
    suppression_vignette: f32,
    time_s: f32,
    rng: u32,
    // Indices into `instances`
    viewmodel_indices: [usize; 2],
    grenade_inst_idx: usize,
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

        // Smoothly decaying HW RT shadow-casting muzzle flash light (0.16s decay so 4K TAA penumbra is silky-clean)!
        if self.flash_lights.len() < 2 {
            self.flash_lights.push(MuzzleFlashLight {
                pos: muzzle_pos + fwd * 0.35,
                color: [1.0, 0.62, 0.22],
                intensity: if is_heavy { 34.0 } else { 22.0 },
                radius: 13.0,
                ttl_s: 0.16,
                max_ttl_s: 0.16,
            });
        }

        // Crisp HDR muzzle starburst + sparks
        self.spawn_spark(SparkParticle {
            pos: muzzle_pos + fwd * 0.07,
            vel: fwd * 2.5,
            age: 0.0,
            life: 0.042,
            size_start: if is_heavy { 0.13 } else { 0.095 },
            size_end: 0.015,
            color_start: [28.0, 14.0, 3.8],
            color_end: [10.0, 2.5, 0.3],
            gravity_scale: 0.0,
        });
        for _ in 0..14 {
            let spread_r = self.next_signed() * 0.35;
            let spread_u = self.next_signed() * 0.35;
            let speed = 6.0 + self.next_f32() * 14.0;
            let life = 0.045 + self.next_f32() * 0.065;
            let size_start = 0.022 + self.next_f32() * 0.022;
            let p_dir = (fwd + right * spread_r + up * spread_u).normalize();
            self.spawn_spark(SparkParticle {
                pos: muzzle_pos + fwd * 0.09,
                vel: p_dir * speed,
                age: 0.0,
                life,
                size_start,
                size_end: 0.003,
                color_start: [26.0, 11.0, 2.0],
                color_end: [6.0, 1.2, 0.12],
                gravity_scale: 0.45,
            });
        }
        // Ejected spinning brass shell casing glint to the right
        let eject_r = 2.6 + self.next_f32() * 1.1;
        let eject_u = 1.8 + self.next_f32() * 0.8;
        self.spawn_spark(SparkParticle {
            pos: muzzle_pos - fwd * 0.42 + right * 0.06,
            vel: right * eject_r + up * eject_u,
            age: 0.0,
            life: 0.48,
            size_start: 0.022,
            size_end: 0.016,
            color_start: [14.0, 9.5, 2.2],
            color_end: [4.5, 3.0, 0.8],
            gravity_scale: 1.0,
        });
    }

    fn trigger_impact_vfx(&mut self, pos: Vec3, normal: Vec3, material: SurfaceMaterial) {
        self.total_impacts += 1;
        let n = normal.normalize_or_zero();
        let ref_up = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        let t1 = n.cross(ref_up).normalize();
        let t2 = n.cross(t1).normalize();

        // Persistent world-space bullet crater + glowing cooling ember decal
        let decal = ProjectedDecal {
            center: (pos + n * 0.01).to_array(),
            radius: 0.16 + self.next_f32() * 0.10,
            normal: n.to_array(),
            opacity: 0.92,
            color: [0.05, 0.045, 0.04],
            emissive: if matches!(material, SurfaceMaterial::SteelPlate) { 2.4 } else { 1.3 },
        };
        if self.decals.len() >= MAX_PROJECTED_DECALS {
            self.decals.pop_front();
        }
        self.decals.push_back((decal, 0.0));

        // High-velocity molten stone/steel ricochet spark shower!
        let spark_count = if matches!(material, SurfaceMaterial::SteelPlate) { 30 } else { 20 };
        for _ in 0..spark_count {
            let a = self.next_signed() * 0.85;
            let b = self.next_signed() * 0.85;
            let spd = 3.5 + self.next_f32() * 11.5;
            let n_scale = 0.65 + self.next_f32() * 0.8;
            let life = 0.24 + self.next_f32() * 0.45;
            let size_start = 0.024 + self.next_f32() * 0.018;
            let v = (n * n_scale + t1 * a + t2 * b).normalize() * spd;
            self.spawn_spark(SparkParticle {
                pos: pos + n * 0.04,
                vel: v,
                age: 0.0,
                life,
                size_start,
                size_end: 0.004,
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
        // Blinding RT shockwave fireball light (smoothly decays for crisp 4K RT reflections & shadows)!
        self.flash_lights.clear();
        self.flash_lights.push(MuzzleFlashLight {
            pos: pos + Vec3::new(0.0, 0.95, 0.0),
            color: [1.0, 0.52, 0.14],
            intensity: 78.0,
            radius: 22.0,
            ttl_s: 0.32,
            max_ttl_s: 0.32,
        });
        // Blast scorch crater decal
        if self.decals.len() >= MAX_PROJECTED_DECALS {
            self.decals.pop_front();
        }
        self.decals.push_back((
            ProjectedDecal {
                center: [pos.x, 0.02, pos.z],
                radius: 1.35,
                normal: [0.0, 1.0, 0.0],
                opacity: 0.95,
                color: [0.03, 0.025, 0.02],
                emissive: 3.2,
            },
            0.0,
        ));
        // Expanding volumetric smoke plume
        self.smoke_plumes.push((pos + Vec3::new(0.0, 1.2, 0.0), 3.6, 0.0));
        if self.smoke_plumes.len() > 6 {
            self.smoke_plumes.remove(0);
        }
        // Incandescent fireball core + 160 shrapnel sparks
        for i in 0..160 {
            let is_core = i < 28;
            let theta = self.next_f32() * std::f32::consts::TAU;
            let elev = if is_core { self.next_f32() * 0.9 } else { 0.08 + self.next_f32() * 1.1 };
            let dir = Vec3::new(theta.cos() * elev.cos(), elev.sin(), theta.sin() * elev.cos()).normalize();
            let spd = if is_core { 1.5 + self.next_f32() * 4.5 } else { 7.0 + self.next_f32() * 18.0 };
            let off_r = self.next_f32() * 0.35;
            let life = if is_core { 0.22 + self.next_f32() * 0.20 } else { 0.45 + self.next_f32() * 0.85 };
            let size_start = if is_core { 0.42 + self.next_f32() * 0.32 } else { 0.042 + self.next_f32() * 0.03 };
            self.spawn_spark(SparkParticle {
                pos: pos + Vec3::new(0.0, 0.35, 0.0) + dir * off_r,
                vel: dir * spd,
                age: 0.0,
                life,
                size_start,
                size_end: if is_core { 0.08 } else { 0.006 },
                color_start: if is_core { [48.0, 22.0, 4.5] } else { [34.0, 14.0, 2.2] },
                color_end: [5.0, 0.9, 0.1],
                gravity_scale: if is_core { -0.22 } else { 1.0 },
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
            self.camera_shake = (self.camera_shake + 0.042).min(0.28);
            self.trigger_muzzle_vfx(muzzle_pos, aim_dir, false);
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

        // Update frag grenade flight & detonation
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
            instances[self.grenade_inst_idx].mesh.position = self.grenade.pos.to_array();
            instances[self.grenade_inst_idx].mesh.yaw = self.time_s * 9.0;
            if self.grenade.fuse_s <= 0.0 {
                let gpos = self.grenade.pos;
                self.grenade.active = false;
                instances[self.grenade_inst_idx].mesh.position = [0.0, -50.0, 0.0];
                self.detonate_grenade(gpos);
            }
        }

        // Step Bravo Tactical Squad AI
        self.squad_bravo.step(dt, player_eye);

        // Update operators: cover peek, aiming, firing real BallisticSim rounds
        let mut pending_shots: Vec<(u32, Vec3, Vec3, bool)> = Vec::new();
        for op_idx in 0..self.operators.len() {
            let is_alpha = self.operators[op_idx].is_alpha;
            self.operators[op_idx].weapon.step(dt, true);
            if self.operators[op_idx].weapon.ammo_in_mag == 0 {
                self.operators[op_idx].weapon.start_reload();
            }

            // Smooth cover peek oscillation (or Bravo AI position for ground Bravo units)
            let phase = self.time_s * 1.45 + self.operators[op_idx].peek_phase;
            let peek_z = phase.sin() * 0.42;
            let mut pos = self.operators[op_idx].base_pos + Vec3::new(0.0, 0.0, peek_z);
            if !is_alpha {
                if let Some(ai) = self
                    .squad_bravo
                    .agents
                    .iter()
                    .find(|a| a.id == self.operators[op_idx].id)
                {
                    // Keep balcony sniper on balcony, move courtyard Bravo with TacticalSquadAi
                    if self.operators[op_idx].base_pos.y < 1.0 {
                        pos = Vec3::new(ai.position.x.clamp(2.8, 9.0), 0.0, ai.position.z.clamp(-2.8, 2.8));
                    }
                }
            }
            self.operators[op_idx].pos = pos;

            // Choose an opposing target across the courtyard
            let target_pos = if is_alpha {
                Vec3::new(5.8 + (phase * 0.7).cos() * 1.5, 1.35 + (phase * 1.3).sin() * 0.4, (phase * 0.9).sin() * 1.8)
            } else {
                Vec3::new(-5.8 + (phase * 0.6).cos() * 1.2, 1.32, (phase * 0.8).sin() * 1.8)
            };
            let to_target = target_pos - (pos + Vec3::new(0.0, 1.25, 0.0));
            let yaw = to_target.x.atan2(to_target.z);
            self.operators[op_idx].yaw = yaw;

            // Update all 3 sub-mesh instances for this operator
            for idx in self.operators[op_idx].inst_indices {
                instances[idx].mesh.position = pos.to_array();
                instances[idx].mesh.yaw = yaw;
            }

            // Realistic burst fire pacing
            self.operators[op_idx].burst_cooldown_s -= dt;
            if self.operators[op_idx].burst_cooldown_s <= 0.0 {
                if self.operators[op_idx].burst_left == 0 {
                    self.operators[op_idx].burst_left = 3 + (op_idx as u8 % 3);
                    self.operators[op_idx].burst_cooldown_s = 0.08;
                } else {
                    let y_h = if self.operators[op_idx].crouching { 1.02 } else { 1.36 };
                    let fwd = to_target.normalize_or_zero();
                    let muzzle = pos + Vec3::new(0.0, y_h, 0.0) + fwd * 0.95;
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
        for (_, muzzle, dir, is_heavy) in pending_shots {
            self.trigger_muzzle_vfx(muzzle, dir, is_heavy);
        }

        // Step real exterior & terminal ballistics under 3D wind!
        let hits: Vec<_> = self.ballistics.step(dt, self.time_s, &self.wind).to_vec();
        for h in hits {
            self.trigger_impact_vfx(h.position, h.normal, h.material);
        }

        // Check enemy bullet-whiz near camera & Bravo squad
        let segs: Vec<(u32, Vec3, Vec3)> = self
            .ballistics
            .projectiles
            .iter()
            .map(|p| (p.owner_id, p.prev_position, p.position))
            .collect();
        for (owner, a, b) in segs {
            self.squad_bravo.apply_bullet_whiz(a, b);
            if owner >= 200 {
                let d = player_eye.distance(b);
                if d < 2.8 {
                    self.suppression_vignette = (self.suppression_vignette + 0.22).min(0.55);
                }
            }
        }

        // Record lag-comp timeline tick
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

        // Update flash lights & cooling impact decals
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

        // Update sparks physics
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

        // Position FPS M4A1 viewmodel (or hide below floor in external camera modes)
        if show_viewmodel {
            let ads = self.player_weapon.ads_blend;
            let kick = self.player_weapon.recoil.pos[2];
            let sway_x = (self.time_s * 1.9).sin() * 0.005 * (1.0 - 0.7 * ads);
            let sway_y = (self.time_s * 3.8).cos() * 0.004 * (1.0 - 0.7 * ads);
            let right_off = 0.20 * (1.0 - ads) + sway_x;
            let down_off = -0.17 * (1.0 - 0.38 * ads) + sway_y;
            let fwd_off = 0.42 - kick * 0.85;
            let vm_pos = player_eye + cam_fwd * fwd_off + cam_right * right_off + cam_up * down_off;
            let vm_yaw = cam_fwd.x.atan2(cam_fwd.z) + self.player_weapon.recoil.rot[1] * 0.4;
            for idx in self.viewmodel_indices {
                instances[idx].mesh.position = vm_pos.to_array();
                instances[idx].mesh.yaw = vm_yaw;
                instances[idx].mesh.scale = 1.0;
            }
        } else {
            for idx in self.viewmodel_indices {
                instances[idx].mesh.position = [0.0, -60.0, 0.0];
            }
        }
    }

    fn build_gpu_particles(&self) -> Vec<ParticleGpu> {
        let mut out = Vec::with_capacity(self.sparks.len() + self.ballistics.projectiles.len() * 8);

        // 1. Razor-sharp 14-segment tapered 3D HDR supersonic tracer streaks along every live round!
        for p in &self.ballistics.projectiles {
            let dir = p.velocity.normalize_or_zero();
            let streak_len = (p.velocity.length() * 0.0032).clamp(0.55, 2.2);
            for seg in 0..14 {
                let frac = seg as f32 / 13.0;
                let pos = p.position - dir * (frac * streak_len);
                let size = 0.015 * (1.0 - 0.65 * frac);
                let glow = 1.0 - 0.72 * frac;
                out.push(ParticleGpu {
                    pos_size: [pos.x, pos.y, pos.z, size],
                    color_alpha: [30.0 * glow, 11.5 * glow * glow, 1.8 * glow * glow, 0.98 * glow],
                });
            }
        }

        // 2. Sparks, muzzle flash starbursts, ejected brass, and grenade shrapnel
        for s in &self.sparks {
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
        // 3. 3D Wind-Driven Rain Streaks (Thunderstorm) or Swirling Snow Flurries (Blizzard)
        if self.weather_mode == 0 || self.weather_mode == 1 {
            let is_snow = self.weather_mode == 1;
            let count = if is_snow { 460u32 } else { 320u32 };
            let wind_v = self.weather.wind.sample(Vec3::new(0.0, 3.0, 0.0), self.time_s);
            let fall_dir = Vec3::new(
                wind_v.x * if is_snow { 0.25 } else { 0.14 },
                if is_snow { -2.4 } else { -13.5 },
                wind_v.z * if is_snow { 0.25 } else { 0.14 },
            );
            let streak_dir = fall_dir.normalize_or_zero();
            let flash_tint = 1.0 + self.lightning_boost * 2.2;
            for i in 0..count {
                let h1 = i.wrapping_mul(2654435761) ^ 0x517CC1B7;
                let h2 = h1.wrapping_mul(2246822519);
                let h3 = h2.wrapping_mul(3266489917);
                let rx = ((h1 & 0xFFFF) as f32 / 65535.0) * 18.0 - 9.0;
                let rz = ((h2 & 0xFFFF) as f32 / 65535.0) * 4.4 - 2.2;
                let ry0 = ((h3 & 0xFFFF) as f32 / 65535.0) * 9.5;
                let fall_speed = if is_snow { 1.6 } else { 11.0 };
                let y = (ry0 - self.time_s * fall_speed).rem_euclid(9.5) + 0.15;
                let x = (rx + self.time_s * fall_dir.x * 0.22 + 9.0).rem_euclid(18.0) - 9.0;
                let z = (rz + (self.time_s * 1.4 + i as f32).sin() * if is_snow { 0.35 } else { 0.04 }).clamp(-2.4, 2.4);
                let base = Vec3::new(x, y, z);
                if is_snow {
                    out.push(ParticleGpu {
                        pos_size: [base.x, base.y, base.z, 0.018 + (i % 4) as f32 * 0.005],
                        color_alpha: [1.55, 1.72, 2.05, 0.65],
                    });
                } else {
                    // 3-dot diagonal rain streak catching storm lightning & muzzle glow
                    for s in 0..3 {
                        let p = base - streak_dir * (s as f32 * 0.11);
                        out.push(ParticleGpu {
                            pos_size: [p.x, p.y, p.z, 0.0075],
                            color_alpha: [0.52 * flash_tint, 0.70 * flash_tint, 1.05 * flash_tint, 0.42],
                        });
                    }
                }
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

    fn build_decals(&self) -> Vec<ProjectedDecal> {
        self.decals.iter().map(|(d, _)| *d).collect()
    }

    fn build_smoke_volumes(&self) -> Vec<LocalFogVolume> {
        let mut vols = vec![
            LocalFogVolume {
                center: [-1.0, 1.2, -0.3],
                radius: 2.8,
                color: [0.68, 0.62, 0.56],
                density: 0.028,
            },
            LocalFogVolume {
                center: [3.2, 1.5, 0.5],
                radius: 3.2,
                color: [0.72, 0.60, 0.50],
                density: 0.034,
            },
        ];
        for &(pos, rad, age) in &self.smoke_plumes {
            let fade = (1.0 - age / 8.0).clamp(0.0, 1.0);
            if fade > 0.05 && vols.len() < aether_render::MAX_LOCAL_FOG_VOLUMES {
                vols.push(LocalFogVolume {
                    center: [pos.x, pos.y + age * 0.22, pos.z],
                    radius: rad,
                    color: [0.46, 0.42, 0.38],
                    density: 0.14 * fade,
                });
            }
        }
        vols
    }
}

// ============================================================================
// Scene Loader (Khronos Sponza 262k + Tactical Combat Geometry)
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
    sponza_tris: usize,
}

fn setup_gunfight_scene(renderer: &mut Renderer) -> Result<LoadedGunfightWorld, Box<dyn Error>> {
    let engine_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sponza_path = engine_root.join("../evidence/sponza-source/Sponza.gltf");
    let hdr_path = engine_root.join("../evidence/unreal-sponza-traversal/Input/Courtyard.hdr");

    let imported = import_asset(
        &sponza_path,
        &ImportOptions {
            convention: ChannelConvention::Gltf,
            max_texture_dim: 2048,
            ..ImportOptions::default()
        },
    )?;

    let sponza_tris: usize = imported.parts.iter().map(|p| p.mesh.indices.len() / 3).sum();
    let mut meshes: Vec<IndexedMesh> = imported.parts.iter().map(|p| p.mesh.clone()).collect();
    let img_map = |opt: Option<usize>| -> Option<RgbaMap<'_>> {
        opt.and_then(|idx| imported.images.get(idx)).map(|t| RgbaMap {
            width: t.width,
            height: t.height,
            rgba: &t.rgba,
        })
    };
    let mut materials: Vec<Option<IndexedMaterial<'_>>> = imported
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

    let mut instances: Vec<TemporalInstance> = imported
        .parts
        .iter()
        .enumerate()
        .map(|(i, p)| TemporalInstance {
            id: (i + 1) as u64,
            mesh: MeshInstance {
                position: [0.0; 3],
                scale: 1.0,
                yaw: 0.0,
                albedo: p.base_color_factor,
                metallic: p.metallic_factor,
                roughness: p.roughness_factor,
            },
        })
        .collect();

    let mut next_inst_id = (instances.len() + 100) as u64;
    let mut push_prop = |mesh: IndexedMesh, mi: MeshInstance| -> usize {
        let idx = meshes.len();
        meshes.push(mesh);
        materials.push(None);
        instances.push(TemporalInstance {
            id: next_inst_id,
            mesh: mi,
        });
        next_inst_id += 1;
        idx
    };

    // 1. Tactical Cover Props in Sponza Courtyard
    let cover_specs: [(IndexedMesh, MeshInstance, SurfaceMaterial, Vec3); 6] = [
        (
            make_jersey_barrier_mesh(),
            MeshInstance::dielectric([-3.6, 0.0, -1.1], 1.0, [0.42, 0.40, 0.37], 0.78),
            SurfaceMaterial::Concrete,
            Vec3::new(0.7, 1.05, 2.2),
        ),
        (
            make_sandbag_bunker_mesh(),
            MeshInstance::dielectric([-3.2, 0.0, 1.6], 1.0, [0.48, 0.40, 0.28], 0.88),
            SurfaceMaterial::Wood,
            Vec3::new(0.6, 1.0, 2.0),
        ),
        (
            make_ammo_crate_mesh(),
            MeshInstance { position: [-1.2, 0.0, -1.9], scale: 1.0, yaw: 0.35, albedo: [0.18, 0.22, 0.14], metallic: 0.62, roughness: 0.40 },
            SurfaceMaterial::SteelPlate,
            Vec3::new(1.1, 0.8, 0.8),
        ),
        (
            make_jersey_barrier_mesh(),
            MeshInstance::dielectric([3.6, 0.0, 1.0], 1.0, [0.40, 0.39, 0.36], 0.78),
            SurfaceMaterial::Concrete,
            Vec3::new(0.7, 1.05, 2.2),
        ),
        (
            make_sandbag_bunker_mesh(),
            MeshInstance::dielectric([3.8, 0.0, -1.5], 1.0, [0.46, 0.38, 0.26], 0.88),
            SurfaceMaterial::Wood,
            Vec3::new(0.6, 1.0, 2.0),
        ),
        (
            make_ammo_crate_mesh(),
            MeshInstance { position: [1.5, 0.0, 1.8], scale: 1.0, yaw: -0.25, albedo: [0.22, 0.24, 0.18], metallic: 0.65, roughness: 0.38 },
            SurfaceMaterial::SteelPlate,
            Vec3::new(1.1, 0.8, 0.8),
        ),
    ];

    let mut ballistics = BallisticSim::new();
    // Courtyard marble floor collider
    ballistics.add_collider(BallisticCollider {
        id: 1,
        min: Vec3::new(-16.0, -0.5, -10.0),
        max: Vec3::new(16.0, 0.02, 10.0),
        material: SurfaceMaterial::Concrete,
    });
    // Sponza limestone colonnade pillar rows (Z = +/-3.4)
    let mut col_id = 10u32;
    for px in [-8.2_f32, -4.8, -1.5, 1.8, 5.1, 8.4] {
        for pz in [-3.4_f32, 3.4] {
            ballistics.add_collider(BallisticCollider {
                id: col_id,
                min: Vec3::new(px - 0.45, 0.0, pz - 0.45),
                max: Vec3::new(px + 0.45, 4.5, pz + 0.45),
                material: SurfaceMaterial::Concrete,
            });
            col_id += 1;
        }
    }
    for (mesh, mi, mat, sz) in cover_specs {
        let c = Vec3::from_array(mi.position);
        ballistics.add_collider(BallisticCollider {
            id: col_id,
            min: Vec3::new(c.x - sz.x * 0.5, 0.0, c.z - sz.z * 0.5),
            max: Vec3::new(c.x + sz.x * 0.5, sz.y, c.z + sz.z * 0.5),
            material: mat,
        });
        col_id += 1;
        push_prop(mesh, mi);
    }

    // 2. 6 Articulated Tactical Operators (3 Alpha West, 3 Bravo East incl. 2nd-floor marksman)
    let op_configs: [(u32, bool, Vec3, bool, [f32; 3], WeaponSpec, f32); 6] = [
        // Alpha Squad (Dark Olive / Ranger Green tactical gear)
        (101, true,  Vec3::new(-4.5, 0.0, -1.25), true,  [0.10, 0.13, 0.08], WeaponSpec::m4a1_carbine(), 0.0),
        (102, true,  Vec3::new(-3.9, 0.0,  1.25), false, [0.12, 0.14, 0.09], WeaponSpec::m4a1_carbine(), 1.9),
        (103, true,  Vec3::new(-6.8, 0.0,  0.95), false, [0.11, 0.13, 0.09], WeaponSpec::ak74m_rifle(),  3.7),
        // Bravo Squad (Charcoal / Desert Coyote opfor gear + 2nd floor sniper)
        (201, false, Vec3::new( 4.6, 0.0,  0.95), true,  [0.14, 0.11, 0.09], WeaponSpec::ak74m_rifle(),  0.7),
        (202, false, Vec3::new( 5.0, 0.0, -1.15), false, [0.09, 0.09, 0.11], WeaponSpec::ak74m_rifle(),  2.4),
        (203, false, Vec3::new( 5.4, 4.55, -2.4), true,  [0.08, 0.09, 0.10], WeaponSpec::m24_sniper(),   4.2),
    ];

    let mut squad_bravo = TacticalSquadAi::new();
    squad_bravo.add_cover(1, Vec3::new(4.9, 0.0, 1.1), Vec3::NEG_X, false);
    squad_bravo.add_cover(2, Vec3::new(5.2, 0.0, -1.5), Vec3::NEG_X, false);
    squad_bravo.add_cover(3, Vec3::new(7.4, 0.0, 0.2), Vec3::NEG_X, true);

    let mut operators = Vec::new();
    for (id, is_alpha, pos, crouching, gear_col, wspec, phase) in op_configs {
        let (gear_m, metal_m, skin_m) = make_tactical_operator_meshes(crouching);
        let yaw = if is_alpha { std::f32::consts::FRAC_PI_2 } else { -std::f32::consts::FRAC_PI_2 };
        let i0 = push_prop(gear_m, MeshInstance::dielectric(pos.to_array(), 1.0, gear_col, 0.78));
        let i1 = push_prop(
            metal_m,
            MeshInstance {
                position: pos.to_array(),
                scale: 1.0,
                yaw,
                albedo: [0.09, 0.095, 0.105],
                metallic: 0.86,
                roughness: 0.30,
            },
        );
        let i2 = push_prop(skin_m, MeshInstance::dielectric(pos.to_array(), 1.0, [0.36, 0.24, 0.18], 0.56));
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
            inst_indices: [i0, i1, i2],
        });
    }

    // 3. First-Person M4A1 SOPMOD Viewmodel (body + glowing crimson holo dot)
    let (vm_body, vm_reticle) = make_fps_viewmodel_meshes();
    let vm0 = push_prop(
        vm_body,
        MeshInstance {
            position: [0.0, -60.0, 0.0],
            scale: 1.0,
            yaw: 0.0,
            albedo: [0.08, 0.085, 0.095],
            metallic: 0.88,
            roughness: 0.28,
        },
    );
    let vm1 = push_prop(
        vm_reticle,
        MeshInstance::dielectric([0.0, -60.0, 0.0], 1.0, [1.0, 0.1, 0.05], 0.2),
    );

    // 4. Frag Grenade mesh
    let gren_idx = push_prop(
        make_grenade_mesh(),
        MeshInstance {
            position: [0.0, -60.0, 0.0],
            scale: 1.0,
            yaw: 0.0,
            albedo: [0.16, 0.22, 0.14],
            metallic: 0.55,
            roughness: 0.42,
        },
    );

    renderer.set_indexed_materials(&meshes, &materials)?;

    // Lighting: Moody European Courtyard.hdr + Golden-Dusk Low Sun + 4 Warm Sponza Braziers
    let (hdr_w, hdr_h, hdr_rgb) = load_hdr_panorama(&hdr_path)?;
    renderer.set_hdr_environment(Some(HdrEnvironment {
        width: hdr_w,
        height: hdr_h,
        rgb: &hdr_rgb,
    }))?;
    renderer.set_ibl_intensity(0.75);
    renderer.set_clear(ClearColor { r: 0.0, g: 0.0, b: 0.0, a: 1.0 });
    renderer.set_light(Light {
        direction: [-0.28, 0.84, 0.42],
        color: [1.0, 0.88, 0.72],
        intensity: 3.4,
    });
    let _ = renderer.set_sun_angular_radius(1.4);

    let base_braziers = vec![
        PointLight::point([-5.8, 1.65, -2.5], [1.0, 0.52, 0.16], 5.5, 8.0, false),
        PointLight::point([-5.8, 1.65,  2.5], [1.0, 0.52, 0.16], 5.5, 8.0, false),
        PointLight::point([ 5.8, 1.65, -2.5], [1.0, 0.52, 0.16], 5.5, 8.0, false),
        PointLight::point([ 5.8, 1.65,  2.5], [1.0, 0.52, 0.16], 5.5, 8.0, false),
    ];
    renderer.set_point_lights(&base_braziers);

    // Full Photoreal DX12 Hardware RT Pipeline (clean zero-stipple deterministic RT shadows!)
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    renderer.set_tone_map(ToneMap::AcesFilmic);
    let _ = renderer.set_exposure(0.95);
    let _ = renderer.set_ray_traced_skylight_samples(4);
    let _ = renderer.set_ray_traced_reflections(1);
    let _ = renderer.set_ray_traced_gi(true);
    renderer.set_rt_denoise(0.85);
    renderer.set_atmosphere(0.0032, 0.12, [0.64, 0.54, 0.44], 0.16, 0.42);

    let mut storm = WeatherSystem::from_preset(WeatherPreset::Thunderstorm);
    storm.surface_wetness = 0.94;
    storm.puddle_level = 0.85;
    storm.snow_coverage = 0.0;

    let sim = GunfightSim {
        ballistics,
        squad_bravo,
        timeline: HitRegTimeline::new(64),
        wind: storm.wind,
        weather: storm,
        weather_mode: 0,
        lightning_boost: 0.0,
        player_weapon: WeaponInstance::new(
            WeaponSpec::m4a1_carbine(),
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
        viewmodel_indices: [vm0, vm1],
        grenade_inst_idx: gren_idx,
        total_shots_fired: 0,
        total_impacts: 0,
    };

    Ok(LoadedGunfightWorld {
        instances,
        sim,
        base_braziers,
        sponza_tris,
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
    let parts = world.sim.build_gpu_particles();
    renderer.set_particles(&parts);
    let pls = world.sim.build_point_lights(&world.base_braziers);
    renderer.set_point_lights(&pls);
    let decs = world.sim.build_decals();
    renderer.set_decals(&decs);
    let smoke = world.sim.build_smoke_volumes();
    renderer.set_local_fog_volumes(&smoke);

    // Dynamic Weather: wet mirror-slick rain reflections / snow accumulation / volumetric storm clouds / lightning!
    let w = &world.sim.weather;
    let lb = world.sim.lightning_boost;
    renderer.set_weather_params(
        w.wind.speed,
        w.surface_wetness,
        w.snow_coverage,
        w.puddle_level,
    );
    if !nvg {
        match world.sim.weather_mode {
            0 => {
                // Thunderstorm: moody brooding storm sky + electric blue-white lightning flashes!
                renderer.set_ibl_intensity(0.42 + lb * 0.72);
                renderer.set_light(Light {
                    direction: [-0.28, 0.84, 0.42],
                    color: [
                        0.68 + lb * 0.10,
                        0.78 + lb * 0.14,
                        0.96 + lb * 0.04,
                    ],
                    intensity: 1.85 + lb * 4.4,
                });
                renderer.set_atmosphere(
                    0.0055,
                    0.12,
                    [0.24 + lb * 0.28, 0.30 + lb * 0.34, 0.42 + lb * 0.42],
                    0.18,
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
                // Blizzard: howling arctic snowstorm with icy blue-white ambient & swirling clouds!
                renderer.set_ibl_intensity(0.62);
                renderer.set_light(Light {
                    direction: [-0.30, 0.78, 0.45],
                    color: [0.80, 0.88, 1.0],
                    intensity: 2.35,
                });
                renderer.set_atmosphere(0.011, 0.10, [0.62, 0.70, 0.80], 0.22, 0.30);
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
                // Clear Dusk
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
        motion_blur_strength: 0.22,
        motion_blur_max_px: 12.0,
        damage_vignette: world.sim.suppression_vignette,
        scope_zoom_mask: if ads { 0.85 } else { 0.0 },
        night_vision: if nvg { 1.0 } else { 0.0 },
        thermal_vision: if thermal { 1.0 } else { 0.0 },
    });
}

// ============================================================================
// Mode 1: High-Res 1080p Showcase + 72-Frame 720p Animated Clip Capture
// ============================================================================

fn run_capture_showcase(out_dir: &Path) -> Result<(), Box<dyn Error>> {
    fs::create_dir_all(out_dir)?;
    let frames_dir = out_dir.join("frames");
    fs::create_dir_all(&frames_dir)?;

    let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))?;
    let info = adapter.get_info();

    // Part A: 4x 1920x1080 Photoreal Keyframes
    let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(1920, 1080, &adapter, true))?;
    let mut world = setup_gunfight_scene(&mut r)?;

    // Warm up firefight so tracers, bullet decals, and drifting gunsmoke are live
    let fps_eye = Vec3::new(-5.9, 1.46, -0.15);
    let fps_target = Vec3::new(4.8, 1.38, 0.15);
    let (fwd, right, up) = camera_basis(fps_eye, fps_target);

    for i in 0..42 {
        if i == 12 || i == 24 || i == 36 || i == 41 {
            let muzzle = fps_eye + fwd * 1.15 + right * 0.16 - up * 0.10;
            world.sim.fire_player_round(muzzle, fwd + Vec3::new(0.0, 0.01, 0.02));
        }
        world.sim.step(1.0 / 30.0, fps_eye, false, &mut world.instances, true, fwd, right, up);
        let cam = Camera {
            eye: fps_eye.to_array(),
            target: fps_target.to_array(),
            up: [0.0, 1.0, 0.0],
            fovy_deg: 56.0,
            znear: 0.08,
            zfar: 180.0,
        };
        push_frame_vfx(&mut r, &world, false, false, false);
        r.set_temporal_scene(cam, &world.instances)?;
        r.frame();
    }
    let rgba1 = pollster::block_on(r.capture_rgba())?;
    save_rgba_png(&out_dir.join("01_fps_muzzle_flash.png"), 1920, 1080, &rgba1)?;

    // Keyframe 2: Unobstructed war-correspondent courtyard crossfire between Alpha & Bravo!
    let cross_eye = Vec3::new(-5.4, 1.85, 0.35);
    let cross_target = Vec3::new(4.2, 1.35, -0.15);
    let (cfwd, cright, cup) = camera_basis(cross_eye, cross_target);
    r.reset_temporal_history();
    for _ in 0..24 {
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
    save_rgba_png(&out_dir.join("02_courtyard_crossfire.png"), 1920, 1080, &rgba2)?;

    // Keyframe 3: Frag Grenade Detonation Fireball + RT Shockwave Shadows (unobstructed courtyard overlook!)
    world.sim.detonate_grenade(Vec3::new(2.2, 0.12, -0.2));
    let gren_eye = Vec3::new(-6.2, 2.25, 1.10);
    let gren_target = Vec3::new(2.6, 1.25, -0.2);
    let (gfwd, gright, gup) = camera_basis(gren_eye, gren_target);
    r.reset_temporal_history();
    for _ in 0..6 {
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
    save_rgba_png(&out_dir.join("03_grenade_detonation.png"), 1920, 1080, &rgba3)?;

    // Keyframe 4: Nocturnal Night-Vision (NVG) Tactical Raid (crisp low-fog moonlight so NVG pops!)
    r.set_ibl_intensity(0.08);
    r.set_atmosphere(0.0006, 0.18, [0.12, 0.18, 0.14], 0.04, 0.25);
    r.set_light(Light {
        direction: [-0.28, 0.84, 0.42],
        color: [0.40, 0.55, 0.85],
        intensity: 0.25,
    });
    world.sim.smoke_plumes.clear();
    r.reset_temporal_history();
    for i in 0..16 {
        if i == 10 || i == 15 {
            let muzzle = fps_eye + fwd * 1.15 + right * 0.16 - up * 0.10;
            world.sim.fire_player_round(muzzle, fwd);
        }
        world.sim.step(1.0 / 30.0, fps_eye, false, &mut world.instances, true, fwd, right, up);
        let cam = Camera {
            eye: fps_eye.to_array(),
            target: fps_target.to_array(),
            up: [0.0, 1.0, 0.0],
            fovy_deg: 56.0,
            znear: 0.08,
            zfar: 180.0,
        };
        push_frame_vfx(&mut r, &world, true, false, false);
        r.set_local_fog_volumes(&[]);
        r.set_temporal_scene(cam, &world.instances)?;
        r.frame();
    }
    let rgba4 = pollster::block_on(r.capture_rgba())?;
    save_rgba_png(&out_dir.join("04_nvg_night_raid.png"), 1920, 1080, &rgba4)?;

    // Measure live 1080p DX12 HW-RT FPS on the full gunfight!
    let samples = r.profile_gpu_frames(30, |_, _, _| Ok(()))?;
    let mut totals: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
    totals.sort_by(|a, b| a.total_cmp(b));
    let p50_1080p = totals[totals.len() / 2];

    drop(r);

    // Part B: 72 Consecutive Real-Time DX12 Frames at 1280x720 for Animated WebP Clip
    let mut r720 = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(1280, 720, &adapter, true))?;
    let mut w720 = setup_gunfight_scene(&mut r720)?;
    for f in 0..72u32 {
        let t = f as f32 / 24.0;
        // Smooth unobstructed war-correspondent dolly inside the open courtyard (Z in [-0.2, +1.2])!
        let eye = Vec3::new(-7.4 + (t * 0.65).sin() * 1.1, 1.52 + (t * 0.9).sin() * 0.10, 1.15 - t * 0.35);
        let target = Vec3::new(3.6, 1.40, -0.15 + (t * 0.5).cos() * 0.35);
        let (bfwd, bright, bup) = camera_basis(eye, target);
        if f == 24 {
            w720.sim.throw_grenade(Vec3::new(-4.5, 1.5, 1.2), Vec3::new(2.4, 0.1, -0.2));
        }
        w720.sim.step(1.0 / 24.0, eye, false, &mut w720.instances, false, bfwd, bright, bup);
        let shake = w720.sim.camera_shake;
        let cam = Camera {
            eye: [
                eye.x + (t * 47.0).sin() * shake * 0.25,
                eye.y + (t * 53.0).cos() * shake * 0.25,
                eye.z,
            ],
            target: target.to_array(),
            up: [0.0, 1.0, 0.0],
            fovy_deg: 52.0,
            znear: 0.1,
            zfar: 180.0,
        };
        push_frame_vfx(&mut r720, &w720, false, false, false);
        r720.set_temporal_scene(cam, &w720.instances)?;
        r720.frame();
        let px = pollster::block_on(r720.capture_rgba())?;
        save_rgba_png(&frames_dir.join(format!("frame_{f:03}.png")), 1280, 720, &px)?;
    }

    println!(
        "{}",
        json!({
            "adapter": info.name,
            "backend": format!("{:?}", info.backend),
            "sponza_triangles": world.sponza_tris,
            "dx12_1080p_gunfight_p50_ms": p50_1080p,
            "dx12_1080p_gunfight_fps": if p50_1080p > 0.0 { 1000.0 / p50_1080p } else { 0.0 },
            "total_shots_fired": world.sim.total_shots_fired + w720.sim.total_shots_fired,
            "total_ballistic_impacts": world.sim.total_impacts + w720.sim.total_impacts,
            "keyframes": [
                out_dir.join("01_fps_muzzle_flash.png").display().to_string(),
                out_dir.join("02_courtyard_crossfire.png").display().to_string(),
                out_dir.join("03_grenade_detonation.png").display().to_string(),
                out_dir.join("04_nvg_night_raid.png").display().to_string(),
            ],
            "clip_frames_dir": frames_dir.display().to_string(),
            "clip_frame_count": 72,
        })
    );
    Ok(())
}

// ============================================================================
// Mode 1B: True Native 4K (3840x2160) Full HW-RT Weather Gunfight Capture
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
    world.sim.set_weather_mode(0); // Thunderstorm: rain-slicked marble RT reflections + storm clouds + rain

    // 1. 4K Native Thunderstorm FPS Muzzle Flash & Wet-Floor RT Reflections
    let fps_eye = Vec3::new(-5.9, 1.46, -0.15);
    let fps_target = Vec3::new(4.8, 1.38, 0.15);
    let (fwd, right, up) = camera_basis(fps_eye, fps_target);
    for i in 0..36 {
        if i == 10 || i == 22 || i == 31 || i == 34 {
            let muzzle = fps_eye + fwd * 1.15 + right * 0.16 - up * 0.10;
            world.sim.fire_player_round(muzzle, fwd + Vec3::new(0.0, 0.01, 0.01));
        }
        world.sim.step(1.0 / 30.0, fps_eye, false, &mut world.instances, true, fwd, right, up);
        let cam = Camera {
            eye: fps_eye.to_array(),
            target: fps_target.to_array(),
            up: [0.0, 1.0, 0.0],
            fovy_deg: 56.0,
            znear: 0.08,
            zfar: 180.0,
        };
        push_frame_vfx(&mut r, &world, false, false, false);
        r.set_temporal_scene(cam, &world.instances)?;
        r.frame();
    }
    let rgba1 = pollster::block_on(r.capture_rgba())?;
    save_rgba_png(&out_dir.join("01_4k_thunderstorm_fps_gunfight.png"), w, h, &rgba1)?;

    // 2. 4K Native Thunderstorm Crossfire + Electric Blue-White Lightning Strike!
    let cross_eye = Vec3::new(-5.4, 1.85, 0.35);
    let cross_target = Vec3::new(4.2, 1.35, -0.15);
    let (cfwd, cright, cup) = camera_basis(cross_eye, cross_target);
    r.reset_temporal_history();
    for i in 0..22 {
        if i >= 16 {
            world.sim.lightning_boost = 0.85;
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

    // 3. 4K Native Thunderstorm Frag Grenade Fireball Reflected in Wet Puddles!
    world.sim.lightning_boost = 0.0;
    world.sim.detonate_grenade(Vec3::new(2.2, 0.12, -0.2));
    let gren_eye = Vec3::new(-6.2, 2.25, 1.10);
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

    // 4. 4K Native Howling Blizzard Gunfight (snow-covered arches, swirling snow, orange muzzle tracers!)
    world.sim.set_weather_mode(1); // Blizzard
    r.reset_temporal_history();
    for i in 0..22 {
        if i == 14 || i == 19 {
            let muzzle = fps_eye + fwd * 1.15 + right * 0.16 - up * 0.10;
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

    // Measure true Native 4K (3840x2160) DX12 HW-RT Weather Gunfight GPU frame timings!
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
            "sponza_triangles": world.sponza_tris,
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
            let class_name = w!("AetherGunfightDemoWindow");
            let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None)? }.into();
            let wnd = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinstance,
                lpszClassName: class_name,
                hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
                ..Default::default()
            };
            unsafe {
                RegisterClassW(&wnd);
            }
            let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: extent[0] as i32,
                bottom: extent[1] as i32,
            };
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
            unsafe {
                let _ = DestroyWindow(self.0);
            }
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
            w!("Aether Engine | 4K DX12 HW-RT Weather Gunfight — SPACE: Fire | Q: ADS | G: Grenade | V: Weather | L: Lightning | N/T: NVG/Thermal | C: Cam"),
        )?;
        let (width, height) = window.size()?;
        let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
        let surface = window.surface(&instance)?;
        let mut surf = pollster::block_on(SurfaceRenderer::open_pbr_taa(
            &instance, surface, width, height, true,
        ))?;
        let mut world = setup_gunfight_scene(surf.renderer_mut())?;
        window.show();

        let mut cam_mode: u8 = 0; // 0=FPS, 1=Crossfire, 2=Orbit, 3=SlowMo
        let mut nvg = false;
        let mut thermal = false;
        let mut prev_c = false;
        let mut prev_n = false;
        let mut prev_t = false;
        let mut prev_g = false;
        let mut prev_r = false;
        let mut prev_v = false;
        let mut prev_l = false;

        let mut player_eye = Vec3::new(-6.2, 1.48, -0.55);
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

            // Toggle hotkeys (edge-triggered)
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

            // Movement & look in FPS mode
            let look_spd = 1.8 * raw_dt;
            if window.key_down(0x25) { yaw -= look_spd; } // Left
            if window.key_down(0x27) { yaw += look_spd; } // Right
            if window.key_down(0x26) { pitch = (pitch + look_spd * 0.7).clamp(-0.65, 0.65); } // Up
            if window.key_down(0x28) { pitch = (pitch - look_spd * 0.7).clamp(-0.65, 0.65); } // Down

            let fwd = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), -yaw.cos() * pitch.cos()).normalize();
            let right = fwd.cross(Vec3::Y).normalize();
            let move_spd = 3.8 * raw_dt;
            if window.key_down(i32::from(b'W')) { player_eye += Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero() * move_spd; }
            if window.key_down(i32::from(b'S')) { player_eye -= Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero() * move_spd; }
            if window.key_down(i32::from(b'D')) { player_eye += right * move_spd; }
            if window.key_down(i32::from(b'A')) { player_eye -= right * move_spd; }
            player_eye.x = player_eye.x.clamp(-10.0, 10.0);
            player_eye.z = player_eye.z.clamp(-2.8, 2.8);

            let ads = window.key_down(i32::from(b'Q')) || window.key_down(i32::from(VK_RBUTTON.0));
            let fire = window.key_down(i32::from(VK_SPACE.0)) || window.key_down(i32::from(VK_LBUTTON.0));
            let g_dn = window.key_down(i32::from(b'G'));
            if g_dn && !prev_g {
                world.sim.throw_grenade(player_eye + fwd * 0.8, Vec3::new(3.2, 0.1, 0.0));
            }
            prev_g = g_dn;

            // Periodic autonomous grenade during live showcase so the courtyard stays explosive
            auto_grenade_timer -= raw_dt;
            if auto_grenade_timer <= 0.0 && !world.sim.grenade.active {
                auto_grenade_timer = 7.5;
                world.sim.throw_grenade(Vec3::new(-4.5, 1.5, 1.2), Vec3::new(2.4, 0.1, -0.2));
            }

            let dt = if cam_mode == 3 { raw_dt * 0.25 } else { raw_dt };
            let (cam_eye, cam_target, show_vm) = match cam_mode {
                0 => {
                    let recoil_p = world.sim.player_weapon.recoil.rot[0];
                    let aim_target = player_eye + fwd * 12.0 + Vec3::new(0.0, recoil_p * 3.5, 0.0);
                    (player_eye, aim_target, true)
                }
                1 => {
                    let t = world.sim.time_s;
                    (
                        Vec3::new(-7.4 + (t * 0.45).sin() * 1.2, 1.46, 1.15),
                        Vec3::new(3.8, 1.42, -0.2),
                        false,
                    )
                }
                2 => {
                    let a = world.sim.time_s * 0.35;
                    (
                        Vec3::new(a.cos() * 7.4, 2.8 + (a * 1.5).sin() * 0.5, a.sin() * 1.35),
                        Vec3::new(0.5, 1.3, 0.0),
                        false,
                    )
                }
                _ => (
                    Vec3::new(-2.8, 1.52, 1.15),
                    Vec3::new(3.8, 1.42, -0.2),
                    false,
                ),
            };

            let (cfwd, cright, cup) = camera_basis(cam_eye, cam_target);
            if fire && show_vm {
                let muzzle = cam_eye + cfwd * 1.12 + cright * 0.15 - cup * 0.10;
                world.sim.fire_player_round(muzzle, cfwd);
            }

            world.sim.step(dt, cam_eye, ads, &mut world.instances, show_vm, cfwd, cright, cup);
            let shake = world.sim.camera_shake;
            let t = world.sim.time_s;
            let cam = Camera {
                eye: [
                    cam_eye.x + (t * 47.0).sin() * shake * 0.22,
                    cam_eye.y + (t * 53.0).cos() * shake * 0.22,
                    cam_eye.z,
                ],
                target: cam_target.to_array(),
                up: [0.0, 1.0, 0.0],
                fovy_deg: if ads && show_vm { 32.0 } else { 54.0 },
                znear: 0.08,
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
