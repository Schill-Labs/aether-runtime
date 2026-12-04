//! Substrate Multi-Lobe BSDF Material System (Clearcoat, Burley SSS Skin, Anisotropic GGX,
//! Marschner Strand Hair, Charlie Sheen Cloth, Thin-Film Iridescence) & Live Debug Viewmodes.

use bytemuck::{Pod, Zeroable};

/// Physically-based BSDF shading model inside a Substrate slab.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SubstrateBxdfModel {
    #[default]
    StandardPbr,
    Clearcoat,
    SubsurfaceSkin,
    AnisotropicMetal,
    MarschnerHair,
    CharlieCloth,
    ThinFilmIridescent,
}

impl SubstrateBxdfModel {
    pub fn model_id(self) -> u32 {
        match self {
            Self::StandardPbr => 0,
            Self::Clearcoat => 1,
            Self::SubsurfaceSkin => 2,
            Self::AnisotropicMetal => 3,
            Self::MarschnerHair => 4,
            Self::CharlieCloth => 5,
            Self::ThinFilmIridescent => 6,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::StandardPbr => "Standard PBR",
            Self::Clearcoat => "Clearcoat",
            Self::SubsurfaceSkin => "Skin SSS",
            Self::AnisotropicMetal => "Anisotropic",
            Self::MarschnerHair => "Marschner Hair",
            Self::CharlieCloth => "Charlie Cloth",
            Self::ThinFilmIridescent => "Iridescent",
        }
    }
}

/// Single Substrate material slab with multi-lobe optical parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct SubstrateSlab {
    pub model: SubstrateBxdfModel,
    pub base_color: [f32; 3],
    pub roughness: f32,
    pub metallic: f32,
    pub f0_ior: f32,
    pub anisotropy: f32,
    pub clearcoat_weight: f32,
    pub clearcoat_roughness: f32,
    pub sss_color: [f32; 3],
    pub sss_radius_mm: f32,
    pub sheen_color: [f32; 3],
    pub sheen_roughness: f32,
    pub hair_melanin: f32,
    pub hair_roughness_long: f32,
    pub hair_roughness_azi: f32,
    pub thin_film_nm: f32,
    pub thin_film_ior: f32,
    pub emissive: [f32; 3],
}

impl Default for SubstrateSlab {
    fn default() -> Self {
        Self {
            model: SubstrateBxdfModel::StandardPbr,
            base_color: [0.72, 0.72, 0.74],
            roughness: 0.42,
            metallic: 0.0,
            f0_ior: 1.5,
            anisotropy: 0.0,
            clearcoat_weight: 0.0,
            clearcoat_roughness: 0.08,
            sss_color: [0.85, 0.28, 0.18],
            sss_radius_mm: 0.0,
            sheen_color: [0.0; 3],
            sheen_roughness: 0.5,
            hair_melanin: 0.45,
            hair_roughness_long: 0.25,
            hair_roughness_azi: 0.35,
            thin_film_nm: 0.0,
            thin_film_ior: 1.38,
            emissive: [0.0; 3],
        }
    }
}

/// Composition operator combining two Substrate slabs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SubstrateLayerOp {
    HorizontalMix { factor: f32 },
    VerticalCoat { coverage: f32, thickness_mm: f32 },
}

/// Composed Substrate material (base slab + optional coat/mix slab).
#[derive(Clone, Debug, PartialEq)]
pub struct SubstrateMaterial {
    pub name: String,
    pub base: SubstrateSlab,
    pub coat: Option<(SubstrateSlab, SubstrateLayerOp)>,
}

impl Default for SubstrateMaterial {
    fn default() -> Self {
        Self::car_paint_clearcoat()
    }
}

impl SubstrateMaterial {
    pub fn car_paint_clearcoat() -> Self {
        Self {
            name: "CarPaintClearcoat".to_string(),
            base: SubstrateSlab {
                model: SubstrateBxdfModel::Clearcoat,
                base_color: [0.68, 0.04, 0.06],
                roughness: 0.28,
                metallic: 0.82,
                clearcoat_weight: 1.0,
                clearcoat_roughness: 0.04,
                ..SubstrateSlab::default()
            },
            coat: Some((
                SubstrateSlab {
                    model: SubstrateBxdfModel::StandardPbr,
                    base_color: [1.0, 1.0, 1.0],
                    roughness: 0.04,
                    f0_ior: 1.54,
                    ..SubstrateSlab::default()
                },
                SubstrateLayerOp::VerticalCoat { coverage: 1.0, thickness_mm: 0.12 },
            )),
        }
    }

    pub fn human_skin_sss() -> Self {
        Self {
            name: "HumanSkinSSS".to_string(),
            base: SubstrateSlab {
                model: SubstrateBxdfModel::SubsurfaceSkin,
                base_color: [0.78, 0.56, 0.45],
                roughness: 0.38,
                metallic: 0.0,
                f0_ior: 1.40,
                sss_color: [0.92, 0.24, 0.14],
                sss_radius_mm: 1.8,
                ..SubstrateSlab::default()
            },
            coat: None,
        }
    }

    pub fn marschner_hair() -> Self {
        Self {
            name: "MarschnerHair".to_string(),
            base: SubstrateSlab {
                model: SubstrateBxdfModel::MarschnerHair,
                base_color: [0.18, 0.11, 0.07],
                roughness: 0.26,
                f0_ior: 1.55,
                hair_melanin: 0.62,
                hair_roughness_long: 0.22,
                hair_roughness_azi: 0.34,
                ..SubstrateSlab::default()
            },
            coat: None,
        }
    }

    pub fn velvet_cloth() -> Self {
        Self {
            name: "VelvetCloth".to_string(),
            base: SubstrateSlab {
                model: SubstrateBxdfModel::CharlieCloth,
                base_color: [0.12, 0.08, 0.34],
                roughness: 0.85,
                sheen_color: [0.46, 0.38, 0.88],
                sheen_roughness: 0.35,
                ..SubstrateSlab::default()
            },
            coat: None,
        }
    }

    pub fn brushed_titanium_aniso() -> Self {
        Self {
            name: "BrushedTitaniumAniso".to_string(),
            base: SubstrateSlab {
                model: SubstrateBxdfModel::AnisotropicMetal,
                base_color: [0.74, 0.72, 0.69],
                roughness: 0.26,
                metallic: 1.0,
                anisotropy: 0.78,
                ..SubstrateSlab::default()
            },
            coat: None,
        }
    }

    pub fn iridescent_oil_slick() -> Self {
        Self {
            name: "IridescentOilSlick".to_string(),
            base: SubstrateSlab {
                model: SubstrateBxdfModel::ThinFilmIridescent,
                base_color: [0.08, 0.10, 0.14],
                roughness: 0.12,
                metallic: 0.45,
                thin_film_nm: 480.0,
                thin_film_ior: 1.48,
                ..SubstrateSlab::default()
            },
            coat: None,
        }
    }

    pub fn from_preset_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "skin" | "sss" | "human_skin_sss" => Self::human_skin_sss(),
            "hair" | "marschner" | "marschner_hair" => Self::marschner_hair(),
            "cloth" | "velvet" | "velvet_cloth" | "charlie" => Self::velvet_cloth(),
            "aniso" | "titanium" | "brushed_titanium_aniso" => Self::brushed_titanium_aniso(),
            "iridescent" | "oil" | "thin_film" | "iridescent_oil_slick" => Self::iridescent_oil_slick(),
            _ => Self::car_paint_clearcoat(),
        }
    }

    /// Pack primary slab parameters into a 16-byte aligned GPU struct.
    pub fn pack_gpu(&self) -> GpuSubstrateSlab {
        let s = &self.base;
        let coat_w = match &self.coat {
            Some((_, SubstrateLayerOp::VerticalCoat { coverage, .. })) => coverage.clamp(0.0, 1.0),
            Some((_, SubstrateLayerOp::HorizontalMix { factor })) => factor.clamp(0.0, 1.0),
            None => s.clearcoat_weight,
        };
        GpuSubstrateSlab {
            base_color_rough: [s.base_color[0], s.base_color[1], s.base_color[2], s.roughness],
            metal_ior_aniso_model: [s.metallic, s.f0_ior, s.anisotropy, s.model.model_id() as f32],
            sss_color_radius: [s.sss_color[0], s.sss_color[1], s.sss_color[2], s.sss_radius_mm],
            sheen_color_rough: [s.sheen_color[0], s.sheen_color[1], s.sheen_color[2], s.sheen_roughness],
            coat_hair_params: [coat_w, s.clearcoat_roughness, s.hair_melanin, s.hair_roughness_long],
            film_emissive: [s.thin_film_nm, s.thin_film_ior, s.hair_roughness_azi, s.emissive[0]],
        }
    }
}

/// 96-byte, 16-byte-aligned GPU Substrate slab descriptor.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct GpuSubstrateSlab {
    pub base_color_rough: [f32; 4],
    pub metal_ior_aniso_model: [f32; 4],
    pub sss_color_radius: [f32; 4],
    pub sheen_color_rough: [f32; 4],
    pub coat_hair_params: [f32; 4],
    pub film_emissive: [f32; 4],
}

/// Unreal-class live editor & diagnostic viewport debug viewmodes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DebugViewMode {
    #[default]
    Lit,
    Wireframe,
    WorldNormals,
    Roughness,
    Metallic,
    ShaderComplexity,
    Meshlets,
    RayTracedShadows,
    ReStirGi,
    Overdraw,
    WorldPartitionCells,
}

impl DebugViewMode {
    pub const ALL: [Self; 11] = [
        Self::Lit,
        Self::Wireframe,
        Self::WorldNormals,
        Self::Roughness,
        Self::Metallic,
        Self::ShaderComplexity,
        Self::Meshlets,
        Self::RayTracedShadows,
        Self::ReStirGi,
        Self::Overdraw,
        Self::WorldPartitionCells,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lit => "lit",
            Self::Wireframe => "wireframe",
            Self::WorldNormals => "world_normals",
            Self::Roughness => "roughness",
            Self::Metallic => "metallic",
            Self::ShaderComplexity => "shader_complexity",
            Self::Meshlets => "meshlets",
            Self::RayTracedShadows => "rt_shadows",
            Self::ReStirGi => "restir_gi",
            Self::Overdraw => "overdraw",
            Self::WorldPartitionCells => "world_partition_cells",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Lit => "Lit",
            Self::Wireframe => "Wire",
            Self::WorldNormals => "Norm",
            Self::Roughness => "Rough",
            Self::Metallic => "Metal",
            Self::ShaderComplexity => "Cmplx",
            Self::Meshlets => "Meshl",
            Self::RayTracedShadows => "RTShd",
            Self::ReStirGi => "GI",
            Self::Overdraw => "Overd",
            Self::WorldPartitionCells => "Cells",
        }
    }

    pub fn shader_index(self) -> u32 {
        match self {
            Self::Lit => 0,
            Self::Wireframe => 1,
            Self::WorldNormals => 2,
            Self::Roughness => 3,
            Self::Metallic => 4,
            Self::ShaderComplexity => 5,
            Self::Meshlets => 6,
            Self::RayTracedShadows => 7,
            Self::ReStirGi => 8,
            Self::Overdraw => 9,
            Self::WorldPartitionCells => 10,
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "wire" | "wireframe" => Self::Wireframe,
            "norm" | "normals" | "world_normals" => Self::WorldNormals,
            "rough" | "roughness" => Self::Roughness,
            "metal" | "metallic" => Self::Metallic,
            "complexity" | "shader_complexity" => Self::ShaderComplexity,
            "meshlet" | "meshlets" | "nanite" => Self::Meshlets,
            "rt_shadows" | "ray_traced_shadows" | "shadows" => Self::RayTracedShadows,
            "gi" | "restir" | "restir_gi" => Self::ReStirGi,
            "overdraw" => Self::Overdraw,
            "cells" | "world_partition" | "world_partition_cells" => Self::WorldPartitionCells,
            _ => Self::Lit,
        }
    }
}

/// WGSL library implementing Substrate multi-lobe BSDFs and Debug Viewmode evaluation.
pub fn substrate_wgsl_library() -> &'static str {
    r#"
struct SubstrateSlabGpu {
    base_color_rough: vec4<f32>,
    metal_ior_aniso_model: vec4<f32>,
    sss_color_radius: vec4<f32>,
    sheen_color_rough: vec4<f32>,
    coat_hair_params: vec4<f32>,
    film_emissive: vec4<f32>,
};

fn eval_burley_sss(n: vec3<f32>, l: vec3<f32>, base_col: vec3<f32>, sss_col: vec3<f32>, radius_mm: f32) -> vec3<f32> {
    let wrap = clamp(radius_mm * 0.25, 0.0, 0.75);
    let ndotl_wrap = clamp((dot(n, l) + wrap) / (1.0 + wrap), 0.0, 1.0);
    let scatter = pow(1.0 - abs(dot(n, l)), 2.0) * clamp(radius_mm * 0.35, 0.0, 1.0);
    return base_col * ndotl_wrap + sss_col * scatter * 0.45;
}

fn eval_charlie_sheen(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, sheen_col: vec3<f32>, sheen_rough: f32) -> vec3<f32> {
    let h = normalize(v + l);
    let ndoth = clamp(dot(n, h), 0.0, 1.0);
    let inv_r = 1.0 / max(sheen_rough * sheen_rough, 0.02);
    let sin2h = max(1.0 - ndoth * ndoth, 0.001);
    let d = (2.0 + inv_r) * pow(sin2h, inv_r * 0.5) / 6.2831853;
    let vis = 1.0 / max(4.0 * (max(dot(n, v), 0.05) + max(dot(n, l), 0.05) - max(dot(n, v), 0.05) * max(dot(n, l), 0.05)), 0.01);
    return sheen_col * d * vis * max(dot(n, l), 0.0);
}

fn eval_aniso_ggx(n: vec3<f32>, t: vec3<f32>, b: vec3<f32>, v: vec3<f32>, l: vec3<f32>, rough: f32, aniso: f32) -> f32 {
    let h = normalize(v + l);
    let aspect = sqrt(max(1.0 - 0.9 * aniso, 0.05));
    let ax = max(rough * rough / aspect, 0.004);
    let ay = max(rough * rough * aspect, 0.004);
    let ht = dot(h, t) / ax;
    let hb = dot(h, b) / ay;
    let hn = max(dot(h, n), 0.0);
    let denom = ht * ht + hb * hb + hn * hn;
    return 1.0 / max(3.14159265 * ax * ay * denom * denom, 0.0001);
}

fn eval_marschner_hair(t: vec3<f32>, v: vec3<f32>, l: vec3<f32>, base_col: vec3<f32>, melanin: f32, rough_l: f32) -> vec3<f32> {
    let sin_tl = dot(t, l);
    let sin_tv = dot(t, v);
    let h_sin = sin_tl + sin_tv;
    let r_lobe = exp(-h_sin * h_sin / max(2.0 * rough_l * rough_l, 0.01));
    let tt_lobe = exp(-(h_sin + 0.12) * (h_sin + 0.12) / max(3.0 * rough_l * rough_l, 0.015));
    let trt_lobe = exp(-(h_sin - 0.18) * (h_sin - 0.18) / max(4.0 * rough_l * rough_l, 0.02));
    let absorb = exp(-vec3<f32>(0.42, 0.72, 1.28) * clamp(melanin, 0.0, 1.0) * 2.5);
    return vec3<f32>(0.28) * r_lobe + base_col * absorb * (tt_lobe * 0.65 + trt_lobe * 0.45);
}

fn eval_thin_film_fresnel(cos_theta: f32, thickness_nm: f32, film_ior: f32) -> vec3<f32> {
    let opd = 2.0 * film_ior * thickness_nm * sqrt(max(1.0 - (1.0 - cos_theta * cos_theta) / (film_ior * film_ior), 0.01));
    let lambda = vec3<f32>(650.0, 510.0, 475.0);
    let phase = 6.2831853 * opd / lambda;
    return 0.5 + 0.5 * cos(phase);
}

fn eval_substrate_slab(slab: SubstrateSlabGpu, n: vec3<f32>, t: vec3<f32>, v: vec3<f32>, l: vec3<f32>) -> vec3<f32> {
    let b = normalize(cross(n, t));
    let base_col = slab.base_color_rough.xyz;
    let rough = clamp(slab.base_color_rough.w, 0.04, 1.0);
    let model = i32(slab.metal_ior_aniso_model.w + 0.5);
    let ndotl = max(dot(n, l), 0.0);
    let h = normalize(v + l);
    let ndoth = max(dot(n, h), 0.0);

    var out = base_col * (ndotl / 3.14159265);
    if (model == 1) {
        let coat_spec = pow(ndoth, 1.0 / max(slab.coat_hair_params.y * slab.coat_hair_params.y, 0.002));
        out = out + vec3<f32>(slab.coat_hair_params.x * coat_spec * 0.35);
    } else if (model == 2) {
        out = eval_burley_sss(n, l, base_col, slab.sss_color_radius.xyz, slab.sss_color_radius.w);
    } else if (model == 3) {
        let d_aniso = eval_aniso_ggx(n, t, b, v, l, rough, slab.metal_ior_aniso_model.z);
        out = base_col * d_aniso * ndotl * 0.25;
    } else if (model == 4) {
        out = eval_marschner_hair(t, v, l, base_col, slab.coat_hair_params.z, slab.coat_hair_params.w);
    } else if (model == 5) {
        out = out + eval_charlie_sheen(n, v, l, slab.sheen_color_rough.xyz, slab.sheen_color_rough.w);
    } else if (model == 6) {
        let irid = eval_thin_film_fresnel(max(dot(n, v), 0.05), slab.film_emissive.x, slab.film_emissive.y);
        out = mix(out, irid * (0.4 + 0.6 * ndotl), 0.72);
    }
    return out;
}

fn eval_debug_viewmode(mode: u32, lit: vec3<f32>, n: vec3<f32>, rough: f32, metal: f32, complexity: f32, cell_hash: f32) -> vec3<f32> {
    if (mode == 2u) { return n * 0.5 + vec3<f32>(0.5); }
    if (mode == 3u) { return vec3<f32>(rough); }
    if (mode == 4u) { return vec3<f32>(metal); }
    if (mode == 5u) { return mix(vec3<f32>(0.05, 0.85, 0.25), vec3<f32>(1.0, 0.12, 0.08), clamp(complexity, 0.0, 1.0)); }
    if (mode == 10u) { return vec3<f32>(fract(cell_hash * 0.37), fract(cell_hash * 0.61), fract(cell_hash * 0.83)); }
    return lit;
}
"#
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substrate_presets_pack_and_viewmodes_roundtrip() {
        assert_eq!(std::mem::size_of::<GpuSubstrateSlab>() % 16, 0);
        for name in ["clearcoat", "skin", "hair", "velvet", "aniso", "iridescent"] {
            let mat = SubstrateMaterial::from_preset_name(name);
            let gpu = mat.pack_gpu();
            assert!(gpu.base_color_rough[3] >= 0.0 && gpu.base_color_rough[3] <= 1.0);
        }
        for mode in DebugViewMode::ALL {
            assert_eq!(DebugViewMode::from_str_lossy(mode.as_str()), mode);
        }
        let wgsl = substrate_wgsl_library();
        assert!(wgsl.contains("fn eval_marschner_hair") && wgsl.contains("fn eval_burley_sss"));
        assert!(wgsl.contains("fn eval_debug_viewmode"));
    }
}
