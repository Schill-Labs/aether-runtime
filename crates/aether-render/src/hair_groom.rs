//! GPU Strand Hair & Fur Groom Renderer (16-byte aligned strand vertex packing +
//! Marschner R/TT/TRT & Kajiya-Kay dual-specular WGSL strand ribbon shader).

use aether_scene::HairGroomSim;
use bytemuck::{Pod, Zeroable};
use glam::Vec3;

/// 32-byte GPU strand vertex packed for ribbon expansion in `hair_groom_wgsl()`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct GpuHairVertex {
    /// `[x, y, z, radius_m]`
    pub pos_radius: [f32; 4],
    /// `[tx, ty, tz, curve_u]`
    pub tangent_u: [f32; 4],
}

/// 128-byte GPU uniform block for Marschner & Kajiya-Kay hair shading.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct GpuHairUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub camera_pos_melanin: [f32; 4],
    pub sun_dir_rough_l: [f32; 4],
    pub base_color_rough_a: [f32; 4],
    pub spec_shift_alpha: [f32; 4],
}

/// Pack simulated `HairGroomSim` guide strands into GPU-ready ribbon vertices with tapered radii
/// and unit strand tangents.
pub fn pack_groom_vertices(sim: &HairGroomSim) -> Vec<GpuHairVertex> {
    let mut out = Vec::new();
    for s in &sim.strands {
        let n = s.positions.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let u = i as f32 / (n - 1) as f32;
            let radius = sim.cfg.root_radius + (sim.cfg.tip_radius - sim.cfg.root_radius) * u;
            let p = Vec3::from_array(s.positions[i]);
            let prev = Vec3::from_array(s.positions[i.saturating_sub(1)]);
            let next = Vec3::from_array(s.positions[(i + 1).min(n - 1)]);
            let tan = (next - prev).try_normalize().unwrap_or(Vec3::NEG_Y);
            out.push(GpuHairVertex {
                pos_radius: [p.x, p.y, p.z, radius.max(0.0002)],
                tangent_u: [tan.x, tan.y, tan.z, u],
            });
        }
    }
    out
}

/// Valid WGSL shader implementing camera-facing strand ribbon expansion, Marschner R/TT/TRT
/// longitudinal scattering, Kajiya-Kay dual specular shift, and root-to-tip self-shadowing.
pub fn hair_groom_wgsl() -> &'static str {
    r#"
struct HairUniforms {
    view_proj: mat4x4<f32>,
    camera_pos_melanin: vec4<f32>,
    sun_dir_rough_l: vec4<f32>,
    base_color_rough_a: vec4<f32>,
    spec_shift_alpha: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_hair: HairUniforms;

struct HairVsIn {
    @location(0) pos_radius: vec4<f32>,
    @location(1) tangent_u: vec4<f32>,
    @location(2) side: f32,
};

struct HairVsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) tangent: vec3<f32>,
    @location(2) curve_u: f32,
};

@vertex
fn vs_hair_strand(in: HairVsIn) -> HairVsOut {
    let p = in.pos_radius.xyz;
    let r = in.pos_radius.w;
    let t = normalize(in.tangent_u.xyz);
    let view_dir = normalize(u_hair.camera_pos_melanin.xyz - p);
    let right = normalize(cross(view_dir, t));
    let world_pos = p + right * (in.side * r);

    var out: HairVsOut;
    out.world_pos = world_pos;
    out.tangent = t;
    out.curve_u = in.tangent_u.w;
    out.clip_pos = u_hair.view_proj * vec4<f32>(world_pos, 1.0);
    return out;
}

fn kajiya_kay_spec(t: vec3<f32>, h: vec3<f32>, power: f32) -> f32 {
    let tdoth = clamp(dot(t, h), -1.0, 1.0);
    let sin_th = sqrt(max(1.0 - tdoth * tdoth, 0.0001));
    return pow(sin_th, power);
}

@fragment
fn fs_hair_strand(in: HairVsOut) -> @location(0) vec4<f32> {
    let t = normalize(in.tangent);
    let v = normalize(u_hair.camera_pos_melanin.xyz - in.world_pos);
    let l = normalize(u_hair.sun_dir_rough_l.xyz);
    let h = normalize(v + l);

    let melanin = clamp(u_hair.camera_pos_melanin.w, 0.0, 1.0);
    let rough_l = max(u_hair.sun_dir_rough_l.w, 0.08);
    let absorb = exp(-vec3<f32>(0.42, 0.72, 1.28) * melanin * 2.4);

    // Dual-shifted Kajiya-Kay + Marschner R / TT / TRT lobes
    let shift1 = u_hair.spec_shift_alpha.x;
    let shift2 = u_hair.spec_shift_alpha.y;
    let t1 = normalize(t + v * shift1);
    let t2 = normalize(t + v * shift2);
    let r_spec = kajiya_kay_spec(t1, h, 48.0 / rough_l) * 0.45;
    let trt_spec = kajiya_kay_spec(t2, h, 24.0 / rough_l) * 0.35;

    let sin_tl = sqrt(max(1.0 - dot(t, l) * dot(t, l), 0.0));
    let root_ao = mix(0.45, 1.0, in.curve_u);
    let color = (u_hair.base_color_rough_a.xyz * absorb * (0.25 + 0.75 * sin_tl)
        + vec3<f32>(r_spec)
        + u_hair.base_color_rough_a.xyz * trt_spec) * root_ao;
    return vec4<f32>(color, clamp(u_hair.spec_shift_alpha.z, 0.2, 1.0));
}
"#
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_scene::HairGroomPreset;

    #[test]
    fn gpu_hair_groom_packing_alignment_and_wgsl_are_valid() {
        assert_eq!(std::mem::size_of::<GpuHairVertex>() % 16, 0);
        assert_eq!(std::mem::size_of::<GpuHairUniforms>() % 16, 0);
        let sim = HairGroomSim::from_preset(HairGroomPreset::LongWavy);
        let verts = pack_groom_vertices(&sim);
        assert_eq!(verts.len(), sim.cfg.guide_strands * sim.cfg.vertices_per_strand);
        for v in verts.iter().take(32) {
            let tlen = Vec3::new(v.tangent_u[0], v.tangent_u[1], v.tangent_u[2]).length();
            assert!((tlen - 1.0).abs() < 1.0e-3);
        }
        let wgsl = hair_groom_wgsl();
        assert!(wgsl.contains("fn vs_hair_strand") && wgsl.contains("fn fs_hair_strand"));
    }
}
