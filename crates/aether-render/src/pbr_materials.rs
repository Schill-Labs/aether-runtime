//! Photorealistic Procedural PBR Material Synthesizer & Architectural Building/Item Builders.
//!
//! Generates deterministic, tileable sRGB Albedo + Tangent-Space Normal + glTF Metallic-Roughness
//! texture sets (`R = AO`, `G = Roughness`, `B = Metallic`) and UV/tangent-mapped architectural
//! geometry (timber/stone shelters, sculpted burlap sandbag bunkers, masonry campfire hearths)
//! so every structure and item in Aether looks physically grounded out of the box.

use crate::{IndexedMesh, MaterialExtras, Vertex};
use glam::{Mat3, Mat4, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PhotorealMaterialKind {
    WeatheredTimber,
    MasonryStone,
    ReinforcedConcrete,
    CorrugatedSteel,
    BrushedSteel,
    RipstopTacticalFabric,
    HumanSkinPores,
    BurlapSandbag,
    WetAsphalt,
}

impl PhotorealMaterialKind {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "timber" | "weathered_timber" | "wood" => Some(Self::WeatheredTimber),
            "stone" | "masonry" | "masonry_stone" => Some(Self::MasonryStone),
            "concrete" | "reinforced_concrete" => Some(Self::ReinforcedConcrete),
            "corrugated_steel" | "roof_steel" | "metal_roof" => Some(Self::CorrugatedSteel),
            "brushed_steel" | "steel" | "metal" => Some(Self::BrushedSteel),
            "ripstop" | "ripstop_fabric" | "fabric" | "tactical_fabric" => {
                Some(Self::RipstopTacticalFabric)
            }
            "skin" | "human_skin" | "human_skin_pores" => Some(Self::HumanSkinPores),
            "burlap" | "sandbag" | "burlap_sandbag" => Some(Self::BurlapSandbag),
            "asphalt" | "wet_asphalt" | "road" => Some(Self::WetAsphalt),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::WeatheredTimber => "weathered_timber",
            Self::MasonryStone => "masonry_stone",
            Self::ReinforcedConcrete => "reinforced_concrete",
            Self::CorrugatedSteel => "corrugated_steel",
            Self::BrushedSteel => "brushed_steel",
            Self::RipstopTacticalFabric => "ripstop_tactical_fabric",
            Self::HumanSkinPores => "human_skin_pores",
            Self::BurlapSandbag => "burlap_sandbag",
            Self::WetAsphalt => "wet_asphalt",
        }
    }

    pub const ALL: [Self; 9] = [
        Self::WeatheredTimber,
        Self::MasonryStone,
        Self::ReinforcedConcrete,
        Self::CorrugatedSteel,
        Self::BrushedSteel,
        Self::RipstopTacticalFabric,
        Self::HumanSkinPores,
        Self::BurlapSandbag,
        Self::WetAsphalt,
    ];
}

#[derive(Clone, Debug)]
pub struct ProceduralPbrTextureSet {
    pub kind: PhotorealMaterialKind,
    pub width: u32,
    pub height: u32,
    pub albedo_rgba: Vec<u8>,
    pub normal_rgba: Vec<u8>,
    pub metallic_roughness_rgba: Vec<u8>,
    pub extras: MaterialExtras,
}

#[derive(Clone)]
pub struct ProceduralBuildingPart {
    pub name: String,
    pub mesh: IndexedMesh,
    pub texcoords: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub material: PhotorealMaterialKind,
}

#[inline]
fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

#[inline]
fn hash_2d(ix: i32, iy: i32, period: i32, seed: u32) -> f32 {
    let wx = ix.rem_euclid(period) as u32;
    let wy = iy.rem_euclid(period) as u32;
    let h = hash_u32(wx.wrapping_mul(374_761_393) ^ wy.wrapping_mul(668_265_263) ^ seed);
    (h as f32) / (u32::MAX as f32)
}

fn tileable_value_noise(u: f32, v: f32, freq: i32, seed: u32) -> f32 {
    let x = u.rem_euclid(1.0) * freq as f32;
    let y = v.rem_euclid(1.0) * freq as f32;
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - ix as f32;
    let fy = y - iy as f32;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let n00 = hash_2d(ix, iy, freq, seed);
    let n10 = hash_2d(ix + 1, iy, freq, seed);
    let n01 = hash_2d(ix, iy + 1, freq, seed);
    let n11 = hash_2d(ix + 1, iy + 1, freq, seed);
    let nx0 = n00 + (n10 - n00) * sx;
    let nx1 = n01 + (n11 - n01) * sx;
    nx0 + (nx1 - nx0) * sy
}

fn tileable_fbm(u: f32, v: f32, base_freq: i32, octaves: u32, seed: u32) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut norm = 0.0f32;
    let mut freq = base_freq.max(1);
    for o in 0..octaves {
        sum += tileable_value_noise(u, v, freq, seed.wrapping_add(o * 1013)) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2;
    }
    if norm > 0.0 { sum / norm } else { 0.5 }
}

fn to_u8_clamped(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Synthesize a tileable photorealistic PBR texture set (`Albedo`, `Tangent Normal`, `Metallic-Roughness`)
/// with physically plausible micro-surface detail and `MaterialExtras`.
pub fn synthesize_pbr_material(
    kind: PhotorealMaterialKind,
    dim: u32,
    seed: u32,
) -> ProceduralPbrTextureSet {
    let d = dim.clamp(32, 1024);
    let count = (d as usize) * (d as usize);
    let mut heights = vec![0.0f32; count];
    let mut albedo_rgba = vec![255u8; count * 4];
    let mut mr_rgba = vec![255u8; count * 4];

    let (normal_strength, extras) = match kind {
        PhotorealMaterialKind::WeatheredTimber => (3.8, MaterialExtras::default()),
        PhotorealMaterialKind::MasonryStone => (4.6, MaterialExtras::default()),
        PhotorealMaterialKind::ReinforcedConcrete => (2.8, MaterialExtras::default()),
        PhotorealMaterialKind::CorrugatedSteel => (4.2, MaterialExtras::default()),
        PhotorealMaterialKind::BrushedSteel => (1.8, MaterialExtras::default()),
        PhotorealMaterialKind::RipstopTacticalFabric => (2.6, MaterialExtras::default()),
        PhotorealMaterialKind::HumanSkinPores => (1.6, MaterialExtras::skin()),
        PhotorealMaterialKind::BurlapSandbag => (3.5, MaterialExtras::default()),
        PhotorealMaterialKind::WetAsphalt => (
            3.2,
            MaterialExtras {
                clearcoat: 0.35,
                clearcoat_roughness: 0.08,
                ..MaterialExtras::default()
            },
        ),
    };

    for y in 0..d {
        let v = (y as f32 + 0.5) / d as f32;
        for x in 0..d {
            let u = (x as f32 + 0.5) / d as f32;
            let idx = (y as usize) * (d as usize) + (x as usize);

            let (rgb, height, rough, metal, ao) = match kind {
                PhotorealMaterialKind::WeatheredTimber => {
                    let plank_rows = 6.0;
                    let row = (v * plank_rows).floor() as i32;
                    let local_v = (v * plank_rows).fract();
                    let row_seed = seed.wrapping_add((row as u32).wrapping_mul(7919));
                    let plank_tint = 0.84 + 0.28 * hash_2d(row, 3, 16, seed);
                    let groove = if !(0.035..=0.965).contains(&local_v) {
                        0.0
                    } else {
                        ((local_v - 0.035).min(0.965 - local_v) / 0.04).clamp(0.0, 1.0)
                    };
                    let grain_warp = tileable_fbm(u * 2.0, v * 8.0, 4, 4, row_seed) * 0.35;
                    let rings = ((v * 42.0 + grain_warp * 12.0).sin() * 0.5 + 0.5).powf(0.75);
                    let micro = tileable_fbm(u, v, 16, 3, seed ^ 0x55);
                    let h = (0.2 + 0.55 * rings + 0.25 * micro) * groove;
                    let base = Vec3::new(0.39, 0.27, 0.18) * plank_tint;
                    let dark_grain = Vec3::new(0.22, 0.14, 0.09) * plank_tint;
                    let col = dark_grain.lerp(base, rings * 0.75 + micro * 0.25) * (0.45 + 0.55 * groove);
                    (col, h, (0.76 + (1.0 - rings) * 0.16).clamp(0.55, 0.96), 0.0, 0.5 + 0.5 * groove)
                }
                PhotorealMaterialKind::MasonryStone => {
                    let rows = 5.0;
                    let cols = 3.0;
                    let row = (v * rows).floor() as i32;
                    let stagger = if row % 2 == 0 { 0.0 } else { 0.5 };
                    let su = (u * cols + stagger).fract();
                    let sv = (v * rows).fract();
                    let bx = (u * cols + stagger).floor() as i32;
                    let mortar_u = su.min(1.0 - su);
                    let mortar_v = sv.min(1.0 - sv);
                    let mortar = (mortar_u.min(mortar_v) / 0.055).clamp(0.0, 1.0);
                    let stone_var = 0.80 + 0.36 * hash_2d(bx, row, 16, seed);
                    let pit = tileable_fbm(u, v, 8, 4, seed);
                    let fine = tileable_fbm(u, v, 24, 3, seed ^ 0xA3);
                    let h = mortar * (0.45 + 0.38 * pit + 0.17 * fine);
                    let stone_col = Vec3::new(0.46, 0.44, 0.40) * stone_var * (0.78 + 0.32 * pit);
                    let mortar_col = Vec3::new(0.29, 0.28, 0.26);
                    let col = mortar_col.lerp(stone_col, mortar);
                    (col, h, (0.82 + (1.0 - mortar) * 0.14 - fine * 0.10).clamp(0.60, 0.98), 0.0, 0.45 + 0.55 * mortar)
                }
                PhotorealMaterialKind::ReinforcedConcrete => {
                    let macro_n = tileable_fbm(u, v, 4, 4, seed);
                    let agg = tileable_fbm(u, v, 24, 3, seed ^ 0x3C);
                    let seam_v = ((v * 2.0).fract()).min(1.0 - (v * 2.0).fract());
                    let seam = (seam_v / 0.015).clamp(0.0, 1.0);
                    let h = (0.35 + 0.35 * macro_n + 0.30 * agg) * (0.75 + 0.25 * seam);
                    let col = Vec3::new(0.50, 0.50, 0.48) * (0.78 + 0.28 * macro_n) * (0.85 + 0.15 * seam);
                    (col, h, (0.78 + (1.0 - agg) * 0.15).clamp(0.62, 0.96), 0.0, 0.72 + 0.28 * seam)
                }
                PhotorealMaterialKind::CorrugatedSteel => {
                    let rib = (u * std::f32::consts::TAU * 10.0).sin() * 0.5 + 0.5;
                    let grime = tileable_fbm(u, v, 6, 4, seed);
                    let rust_mask = ((grime - 0.58) / 0.25).clamp(0.0, 1.0);
                    let h = 0.25 + 0.65 * rib + 0.10 * grime;
                    let steel = Vec3::new(0.36, 0.38, 0.41) * (0.82 + 0.26 * rib);
                    let rust = Vec3::new(0.34, 0.16, 0.09);
                    let col = steel.lerp(rust, rust_mask * 0.72);
                    let metal = (0.86 * (1.0 - rust_mask * 0.85)).clamp(0.05, 0.92);
                    let rough = (0.34 + rust_mask * 0.52 + (1.0 - rib) * 0.08).clamp(0.22, 0.92);
                    (col, h, rough, metal, 0.7 + 0.3 * rib)
                }
                PhotorealMaterialKind::BrushedSteel => {
                    let streak = tileable_fbm(u * 0.5, v * 12.0, 8, 3, seed);
                    let micro = tileable_fbm(u, v, 24, 2, seed ^ 0x91);
                    let h = 0.4 + 0.45 * streak + 0.15 * micro;
                    let col = Vec3::new(0.56, 0.58, 0.61) * (0.84 + 0.22 * streak);
                    (col, h, (0.24 + (1.0 - streak) * 0.18).clamp(0.16, 0.48), 0.92, 0.9)
                }
                PhotorealMaterialKind::RipstopTacticalFabric => {
                    let grid_u = ((u * 24.0).fract() - 0.5).abs();
                    let grid_v = ((v * 24.0).fract() - 0.5).abs();
                    let rip_thread = if grid_u < 0.08 || grid_v < 0.08 { 1.0 } else { 0.0 };
                    let weave = (((u * 128.0).sin() * (v * 128.0).sin()) * 0.5 + 0.5) * 0.35;
                    let wear = tileable_fbm(u, v, 6, 3, seed);
                    let h = 0.35 + 0.35 * rip_thread + weave * 0.3;
                    let olive = Vec3::new(0.24, 0.27, 0.20) * (0.84 + 0.28 * wear);
                    let col = olive * (0.94 + 0.12 * rip_thread);
                    (col, h, (0.84 + (1.0 - rip_thread) * 0.10).clamp(0.72, 0.96), 0.0, 0.8 + 0.2 * rip_thread)
                }
                PhotorealMaterialKind::HumanSkinPores => {
                    let tone = tileable_fbm(u, v, 4, 3, seed);
                    let pores = tileable_fbm(u, v, 32, 3, seed ^ 0x77);
                    let micro_crease = tileable_fbm(u * 2.0, v, 16, 2, seed ^ 0x19);
                    let h = 0.5 + 0.32 * pores + 0.18 * micro_crease;
                    let warm = Vec3::new(0.76, 0.56, 0.45);
                    let blush = Vec3::new(0.80, 0.50, 0.41);
                    let col = warm.lerp(blush, tone * 0.35) * (0.92 + 0.12 * pores);
                    (col, h, (0.42 + (1.0 - pores) * 0.16).clamp(0.32, 0.62), 0.0, 0.88 + 0.12 * pores)
                }
                PhotorealMaterialKind::BurlapSandbag => {
                    let warp = (u * 40.0).sin() * 0.5 + 0.5;
                    let weft = (v * 40.0).sin() * 0.5 + 0.5;
                    let weave = (warp * 0.5 + weft * 0.5) * 0.7 + (warp * weft) * 0.3;
                    let dirt = tileable_fbm(u, v, 5, 4, seed);
                    let h = 0.25 + 0.55 * weave + 0.20 * dirt;
                    let tan = Vec3::new(0.56, 0.47, 0.34);
                    let mud = Vec3::new(0.34, 0.29, 0.21);
                    let col = tan.lerp(mud, (1.0 - dirt) * 0.45) * (0.82 + 0.26 * weave);
                    (col, h, (0.88 + (1.0 - weave) * 0.10).clamp(0.78, 0.98), 0.0, 0.65 + 0.35 * weave)
                }
                PhotorealMaterialKind::WetAsphalt => {
                    let coarse = tileable_fbm(u, v, 12, 4, seed);
                    let grit = tileable_fbm(u, v, 40, 2, seed ^ 0xCC);
                    let puddle = ((tileable_fbm(u, v, 3, 3, seed ^ 0x12) - 0.54) / 0.18).clamp(0.0, 1.0);
                    let h = (0.3 + 0.4 * coarse + 0.3 * grit) * (1.0 - puddle * 0.85);
                    let dry_col = Vec3::new(0.22, 0.23, 0.24) * (0.78 + 0.36 * grit);
                    let col = dry_col * (1.0 - puddle * 0.42);
                    let rough = (0.78 - puddle * 0.68).clamp(0.06, 0.90);
                    (col, h, rough, 0.0, 0.85)
                }
            };

            heights[idx] = height;
            let o = idx * 4;
            albedo_rgba[o] = to_u8_clamped(rgb.x);
            albedo_rgba[o + 1] = to_u8_clamped(rgb.y);
            albedo_rgba[o + 2] = to_u8_clamped(rgb.z);
            albedo_rgba[o + 3] = 255;

            mr_rgba[o] = to_u8_clamped(ao);
            mr_rgba[o + 1] = to_u8_clamped(rough);
            mr_rgba[o + 2] = to_u8_clamped(metal);
            mr_rgba[o + 3] = 255;
        }
    }

    // Derive tileable tangent-space normal map from heightfield via central differences.
    let mut normal_rgba = vec![255u8; count * 4];
    let di = d as usize;
    for y in 0..di {
        let ym = (y + di - 1) % di;
        let yp = (y + 1) % di;
        for x in 0..di {
            let xm = (x + di - 1) % di;
            let xp = (x + 1) % di;
            let dx = (heights[y * di + xp] - heights[y * di + xm]) * normal_strength;
            let dy = (heights[yp * di + x] - heights[ym * di + x]) * normal_strength;
            let n = Vec3::new(-dx, -dy, 1.0).normalize();
            let o = (y * di + x) * 4;
            normal_rgba[o] = to_u8_clamped(n.x * 0.5 + 0.5);
            normal_rgba[o + 1] = to_u8_clamped(n.y * 0.5 + 0.5);
            normal_rgba[o + 2] = to_u8_clamped(n.z * 0.5 + 0.5);
            normal_rgba[o + 3] = 255;
        }
    }

    ProceduralPbrTextureSet {
        kind,
        width: d,
        height: d,
        albedo_rgba,
        normal_rgba,
        metallic_roughness_rgba: mr_rgba,
        extras,
    }
}

struct MeshBuilder {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    texcoords: Vec<[f32; 2]>,
    tangents: Vec<[f32; 4]>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            texcoords: Vec::new(),
            tangents: Vec::new(),
        }
    }

    /// Add an oriented architectural box with world-scaled UVs and crisp outward normals/tangents.
    fn push_box(&mut self, center: Vec3, half: Vec3, xform: Mat4, uv_scale: f32) {
        let nrm_mat = Mat3::from_mat4(xform).inverse().transpose();
        let faces: [(Vec3, Vec3, Vec3, f32, f32, f32); 6] = [
            (Vec3::Z, Vec3::X, Vec3::Y, half.x, half.y, half.z),
            (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y, half.x, half.y, half.z),
            (Vec3::X, Vec3::NEG_Z, Vec3::Y, half.z, half.y, half.x),
            (Vec3::NEG_X, Vec3::Z, Vec3::Y, half.z, half.y, half.x),
            (Vec3::Y, Vec3::X, Vec3::NEG_Z, half.x, half.z, half.y),
            (Vec3::NEG_Y, Vec3::X, Vec3::Z, half.x, half.z, half.y),
        ];
        for (normal, right, up, rw, uh, depth) in faces {
            let fc = center + normal * depth;
            let p0 = xform.transform_point3(fc - right * rw - up * uh);
            let p1 = xform.transform_point3(fc + right * rw - up * uh);
            let p2 = xform.transform_point3(fc + right * rw + up * uh);
            let p3 = xform.transform_point3(fc - right * rw + up * uh);
            let wn = (nrm_mat * normal).normalize_or_zero();
            let wt = (nrm_mat * right).normalize_or_zero();
            let su = (rw * 2.0 * uv_scale).max(0.25);
            let sv = (uh * 2.0 * uv_scale).max(0.25);
            let base = self.vertices.len() as u32;
            for (p, uv) in [
                (p0, [0.0, 0.0]),
                (p1, [su, 0.0]),
                (p2, [su, sv]),
                (p3, [0.0, sv]),
            ] {
                self.vertices.push(Vertex {
                    position: p.to_array(),
                    normal: wn.to_array(),
                });
                self.texcoords.push(uv);
                self.tangents.push([wt.x, wt.y, wt.z, 1.0]);
            }
            self.indices
                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }

    /// Add a sculpted rounded pillow/sandbag or hearth stone (12x6 smooth subdivided ellipsoid).
    fn push_sculpted_pillow(&mut self, center: Vec3, radii: Vec3, xform: Mat4, uv_scale: f32) {
        let nrm_mat = Mat3::from_mat4(xform).inverse().transpose();
        let segs = 12usize;
        let rings = 6usize;
        let base = self.vertices.len() as u32;
        for r in 0..=rings {
            let v = r as f32 / rings as f32;
            let phi = (v - 0.5) * std::f32::consts::PI;
            let cp = phi.cos();
            let sp = phi.sin();
            for s in 0..=segs {
                let u = s as f32 / segs as f32;
                let theta = u * std::f32::consts::TAU;
                let ct = theta.cos();
                let st = theta.sin();
                // Slightly flatten the bottom and pinch ends like a real stuffed sandbag.
                let pinch = 1.0 - 0.14 * (ct * ct);
                let local = Vec3::new(
                    ct * cp * radii.x,
                    (sp * radii.y).max(-radii.y * 0.65) * pinch,
                    st * cp * radii.z * pinch,
                );
                let local_n = Vec3::new(ct * cp / radii.x, sp / radii.y, st * cp / radii.z).normalize_or_zero();
                let local_t = Vec3::new(-st, 0.0, ct).normalize_or_zero();
                let wp = xform.transform_point3(center + local);
                let wn = (nrm_mat * local_n).normalize_or_zero();
                let wt = (nrm_mat * local_t).normalize_or_zero();
                self.vertices.push(Vertex {
                    position: wp.to_array(),
                    normal: if wn.length_squared() < 1e-6 { [0.0, 1.0, 0.0] } else { wn.to_array() },
                });
                self.texcoords.push([u * uv_scale, v * uv_scale]);
                self.tangents.push([wt.x, wt.y, wt.z, 1.0]);
            }
        }
        let stride = (segs + 1) as u32;
        for r in 0..rings as u32 {
            for s in 0..segs as u32 {
                let i0 = base + r * stride + s;
                let i1 = i0 + 1;
                let i2 = i0 + stride + 1;
                let i3 = i0 + stride;
                self.indices.extend_from_slice(&[i0, i2, i1, i0, i3, i2]);
            }
        }
    }

    fn finish(self, name: &str, material: PhotorealMaterialKind, emission: [f32; 3]) -> ProceduralBuildingPart {
        ProceduralBuildingPart {
            name: name.to_string(),
            mesh: IndexedMesh {
                vertices: self.vertices,
                indices: self.indices,
                emission,
            },
            texcoords: self.texcoords,
            tangents: self.tangents,
            material,
        }
    }
}

/// Build a detailed multi-material field shelter / survival cabin with masonry stone foundation,
/// timber corner posts, framed plank walls with recessed window opening & sills, and an overhanging
/// pitched corrugated-steel roof.
pub fn build_photoreal_shelter_cabin(
    origin: [f32; 3],
    yaw: f32,
    width: f32,
    depth: f32,
    height: f32,
) -> Vec<ProceduralBuildingPart> {
    let w = width.clamp(1.8, 8.0);
    let d = depth.clamp(1.6, 8.0);
    let h = height.clamp(2.0, 4.5);
    let hw = w * 0.5;
    let hd = d * 0.5;
    let xform = Mat4::from_translation(Vec3::from_array(origin)) * Mat4::from_rotation_y(yaw);

    // 1. Stone masonry foundation plinth + low retaining sill.
    let mut stone = MeshBuilder::new();
    stone.push_box(Vec3::new(0.0, 0.14, 0.0), Vec3::new(hw + 0.12, 0.14, hd + 0.12), xform, 0.85);
    // Corner stone piers.
    for sx in [-1.0, 1.0] {
        for sz in [-1.0, 1.0] {
            stone.push_box(
                Vec3::new(sx * (hw - 0.08), 0.38, sz * (hd - 0.08)),
                Vec3::new(0.16, 0.12, 0.16),
                xform,
                1.0,
            );
        }
    }

    // 2. Weathered timber framing, corner posts, plank back/side walls with framed window opening.
    let mut timber = MeshBuilder::new();
    let wall_base = 0.28;
    let wall_h = h - wall_base;
    // Four sturdy corner posts.
    for sx in [-1.0, 1.0] {
        for sz in [-1.0, 1.0] {
            timber.push_box(
                Vec3::new(sx * (hw - 0.08), wall_base + wall_h * 0.5, sz * (hd - 0.08)),
                Vec3::new(0.09, wall_h * 0.5, 0.09),
                xform,
                0.7,
            );
        }
    }
    // Back solid timber wall (-Z).
    timber.push_box(
        Vec3::new(0.0, wall_base + wall_h * 0.5, -hd + 0.06),
        Vec3::new(hw - 0.14, wall_h * 0.5, 0.06),
        xform,
        0.65,
    );
    // Left side wall (-X) with recessed window opening + sill & header.
    let win_low = wall_base + wall_h * 0.38;
    let win_high = wall_base + wall_h * 0.78;
    timber.push_box(
        Vec3::new(-hw + 0.06, (wall_base + win_low) * 0.5, 0.0),
        Vec3::new(0.06, (win_low - wall_base) * 0.5, hd - 0.14),
        xform,
        0.65,
    );
    timber.push_box(
        Vec3::new(-hw + 0.06, (win_high + h) * 0.5, 0.0),
        Vec3::new(0.06, (h - win_high) * 0.5, hd - 0.14),
        xform,
        0.65,
    );
    // Window side jambs & protruding sill.
    for sz in [-1.0, 1.0] {
        timber.push_box(
            Vec3::new(-hw + 0.06, (win_low + win_high) * 0.5, sz * (hd * 0.62)),
            Vec3::new(0.06, (win_high - win_low) * 0.5, hd * 0.28),
            xform,
            0.65,
        );
    }
    timber.push_box(
        Vec3::new(-hw + 0.02, win_low, 0.0),
        Vec3::new(0.11, 0.04, hd * 0.42),
        xform,
        0.8,
    );
    // Right side wall (+X) half-wall + top beam so interior shelter is open & readable.
    timber.push_box(
        Vec3::new(hw - 0.06, wall_base + wall_h * 0.24, 0.0),
        Vec3::new(0.06, wall_h * 0.24, hd - 0.14),
        xform,
        0.65,
    );
    // Front doorway header lintel (+Z) & roof rafters.
    timber.push_box(
        Vec3::new(0.0, h - 0.12, hd - 0.08),
        Vec3::new(hw - 0.06, 0.10, 0.08),
        xform,
        0.65,
    );
    for i in 0..4 {
        let tx = -hw + 0.25 + (i as f32 / 3.0) * (w - 0.50);
        timber.push_box(
            Vec3::new(tx, h + 0.14, 0.0),
            Vec3::new(0.055, 0.06, hd + 0.28),
            xform * Mat4::from_rotation_x(0.14),
            0.7,
        );
    }

    // 3. Overhanging pitched corrugated-steel roof.
    let mut roof = MeshBuilder::new();
    let roof_tilt = Mat4::from_translation(Vec3::new(0.0, h + 0.22, 0.0)) * Mat4::from_rotation_x(0.14);
    roof.push_box(Vec3::ZERO, Vec3::new(hw + 0.34, 0.04, hd + 0.36), xform * roof_tilt, 0.9);

    vec![
        stone.finish("shelter_stone_foundation", PhotorealMaterialKind::MasonryStone, [0.0; 3]),
        timber.finish("shelter_timber_frame", PhotorealMaterialKind::WeatheredTimber, [0.0; 3]),
        roof.finish("shelter_corrugated_roof", PhotorealMaterialKind::CorrugatedSteel, [0.0; 3]),
    ]
}

/// Build a curved/staggered sculpted burlap sandbag bunker with timber bracing stakes.
pub fn build_photoreal_sandbag_bunker(
    origin: [f32; 3],
    yaw: f32,
    segments: usize,
    layers: usize,
) -> Vec<ProceduralBuildingPart> {
    let segs = segments.clamp(2, 10);
    let lays = layers.clamp(1, 5);
    let xform = Mat4::from_translation(Vec3::from_array(origin)) * Mat4::from_rotation_y(yaw);

    let mut bags = MeshBuilder::new();
    let mut stakes = MeshBuilder::new();
    let bag_w = 0.44f32;
    let bag_h = 0.18f32;
    let bag_d = 0.24f32;

    for layer in 0..lays {
        let stagger = if layer % 2 == 0 { 0.0 } else { 0.5 };
        let y = bag_h * 0.45 + layer as f32 * (bag_h * 0.94);
        let count = if layer % 2 == 0 { segs } else { segs.saturating_sub(1).max(1) };
        for i in 0..count {
            let t = (i as f32 + stagger) - (segs as f32 - 1.0) * 0.5;
            let x = t * (bag_w * 0.84);
            // Gentle defensive arc curve.
            let z = -(t * t) * 0.04;
            let local_yaw = -t * 0.07;
            let bag_xf = xform * Mat4::from_translation(Vec3::new(x, y, z)) * Mat4::from_rotation_y(local_yaw);
            bags.push_sculpted_pillow(
                Vec3::ZERO,
                Vec3::new(bag_w * 0.54, bag_h * 0.60, bag_d * 0.68),
                bag_xf,
                1.4,
            );
        }
    }

    // Timber vertical bracing stakes behind the sandbag line.
    let stake_h = (lays as f32 * bag_h * 0.96 + 0.14).max(0.48);
    for sx in [-1.0, 0.0, 1.0] {
        let x = sx * (segs as f32 * bag_w * 0.42);
        stakes.push_box(
            Vec3::new(x, stake_h * 0.5, -bag_d * 0.85),
            Vec3::new(0.035, stake_h * 0.5, 0.035),
            xform,
            1.0,
        );
    }

    vec![
        bags.finish("sandbag_bunker_bags", PhotorealMaterialKind::BurlapSandbag, [0.0; 3]),
        stakes.finish("sandbag_bunker_stakes", PhotorealMaterialKind::WeatheredTimber, [0.0; 3]),
    ]
}

/// Build a survival campfire hearth: ring of sculpted masonry stones, crossed split timber logs,
/// and a glowing coal/ember bed.
pub fn build_photoreal_campfire_hearth(origin: [f32; 3]) -> Vec<ProceduralBuildingPart> {
    let xform = Mat4::from_translation(Vec3::from_array(origin));

    let mut stones = MeshBuilder::new();
    let ring_count = 10usize;
    for i in 0..ring_count {
        let ang = (i as f32 / ring_count as f32) * std::f32::consts::TAU;
        let r = 0.46;
        let pos = Vec3::new(ang.cos() * r, 0.09, ang.sin() * r);
        let stone_xf = xform * Mat4::from_translation(pos) * Mat4::from_rotation_y(-ang);
        stones.push_sculpted_pillow(Vec3::ZERO, Vec3::new(0.14, 0.11, 0.12), stone_xf, 1.2);
    }

    let mut logs = MeshBuilder::new();
    for i in 0..4 {
        let ang = (i as f32) * (std::f32::consts::PI * 0.5) + 0.35;
        let log_xf = xform
            * Mat4::from_translation(Vec3::new(ang.cos() * 0.08, 0.13, ang.sin() * 0.08))
            * Mat4::from_rotation_y(ang)
            * Mat4::from_rotation_z(0.28);
        logs.push_box(Vec3::ZERO, Vec3::new(0.28, 0.045, 0.045), log_xf, 1.4);
    }

    let mut coals = MeshBuilder::new();
    coals.push_sculpted_pillow(Vec3::new(0.0, 0.05, 0.0), Vec3::new(0.28, 0.06, 0.28), xform, 1.0);

    vec![
        stones.finish("campfire_hearth_stones", PhotorealMaterialKind::MasonryStone, [0.0; 3]),
        logs.finish("campfire_split_logs", PhotorealMaterialKind::WeatheredTimber, [0.0; 3]),
        coals.finish("campfire_glowing_coals", PhotorealMaterialKind::MasonryStone, [12.0, 3.8, 0.55]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_nine_pbr_materials_synthesize_valid_non_flat_normals() {
        for kind in PhotorealMaterialKind::ALL {
            let tex = synthesize_pbr_material(kind, 64, 42);
            let expected = 64 * 64 * 4;
            assert_eq!(tex.albedo_rgba.len(), expected);
            assert_eq!(tex.normal_rgba.len(), expected);
            assert_eq!(tex.metallic_roughness_rgba.len(), expected);

            let mut sum_b = 0.0f64;
            let mut var_xy = 0.0f64;
            for px in tex.normal_rgba.as_chunks::<4>().0 {
                let nx = (px[0] as f64 - 127.5) / 127.5;
                let ny = (px[1] as f64 - 127.5) / 127.5;
                var_xy += nx * nx + ny * ny;
                sum_b += px[2] as f64;
            }
            let mean_b = sum_b / (64.0 * 64.0);
            assert!(mean_b > 170.0, "{kind:?} normal mean B too low: {mean_b}");
            assert!(var_xy > 0.5, "{kind:?} normal map is flat: var_xy={var_xy}");

            if kind == PhotorealMaterialKind::HumanSkinPores {
                assert!(tex.extras.sss_strength > 0.5, "HumanSkinPores must enable SSS");
            }
        }
    }

    #[test]
    fn architectural_and_survival_builders_produce_valid_geometry() {
        let cabin = build_photoreal_shelter_cabin([0.0, 0.0, 0.0], 0.4, 3.2, 2.6, 2.5);
        let bunker = build_photoreal_sandbag_bunker([2.0, 0.0, 0.0], 0.0, 5, 3);
        let fire = build_photoreal_campfire_hearth([-2.0, 0.0, 0.0]);
        assert_eq!(cabin.len(), 3);
        assert_eq!(bunker.len(), 2);
        assert_eq!(fire.len(), 3);
        for part in cabin.iter().chain(&bunker).chain(&fire) {
            assert!(!part.mesh.vertices.is_empty());
            assert!(!part.mesh.indices.is_empty());
            assert_eq!(part.mesh.indices.len() % 3, 0);
            assert_eq!(part.texcoords.len(), part.mesh.vertices.len());
            assert_eq!(part.tangents.len(), part.mesh.vertices.len());
            for v in &part.mesh.vertices {
                assert!(v.position.iter().all(|c| c.is_finite()));
                assert!(v.normal.iter().all(|c| c.is_finite()));
            }
        }
    }
}
