//! Aether Visibility Buffer (`R32Uint`) + 2-Pass Hi-Z GPU-Driven Material Resolve.
//!
//! Avoids both `wgpu::Features::PRIMITIVE_INDEX` and DX12 `ExecuteIndirect` `SV_VertexID`/`SV_InstanceID`
//! root-constant pitfalls by converting culled `DrawIndexedIndirect` commands into `DrawIndirect`
//! (`first_vertex = 0`, `Instance`-step `draw_slot` LUT) + `VisDrawMeta`, and resolving materials in
//! a fullscreen MRT pass using `array<f32>` vertex pulling, analytic perspective-correct barycentrics,
//! and exact screen-space `uv_dx` / `uv_dy` partial derivatives.

use crate::pso::PsoDeviceExt;
use crate::{
    meshlet::{
        create_cull_bgl, create_prep_pass2_pipeline, extract_frustum_planes, CullUniformsGpu,
        HizPyramid, MeshletCullStats, MeshletDag, MeshletInstanceGpu, MicroMeshSceneGpu,
        CS_PREPARE_PASS2_WGSL, MESHLET_CULL_WGSL,
    },
    pbr::{Camera, DrawVertex, Light, Vertex},
    ray_shadows::{RayShadows, SUN_VISIBILITY},
    temporal::{HDR_FORMAT, MOTION_FORMAT},
    texture::MaterialGpu,
    RenderError,
};
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::{Mat4, Vec3};
use std::cell::Cell;
use std::collections::HashMap;
use wgpu::util::DeviceExt;

pub const MAX_VIS_TEXTURES: u32 = 1024;

#[derive(Clone, Debug)]
pub struct VisMaterialDesc {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub normal_scale: f32,
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    pub base_color_rgba: Option<(u32, u32, Vec<u8>)>,
    /// Optional virtual texture handle ID (`u32::MAX` when using standard bindless texture slots).
    pub vtex_id: Option<u32>,
}

impl Default for VisMaterialDesc {
    fn default() -> Self {
        Self {
            base_color: [1.0, 1.0, 1.0, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0, 0.0, 0.0],
            normal_scale: 1.0,
            alpha_cutoff: 0.0,
            double_sided: false,
            base_color_rgba: None,
            vtex_id: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VisBufferStats {
    pub pass1_visible: u32,
    pub pass2_visible: u32,
    pub pass1_occluded: u32,
    pub occlusion_culled: u32,
    pub visible_meshlets: u32,
    pub visible_triangles: u32,
    pub lod0_drawn: u32,
    pub lod_coarse_drawn: u32,
    pub non_zero_vis_pixels: u64,
    pub tracked_vram_bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct VisIndirectArgsGpu {
    pub vertex_count: u32,
    pub instance_count: u32,
    pub first_vertex: u32,
    pub first_instance: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct VisDrawMetaGpu {
    pub first_index: u32,
    pub base_vertex: i32,
    pub instance_idx: u32,
    pub material_slot: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct VisInstanceGpu {
    pub model: [[f32; 4]; 4],
    pub prev_model: [[f32; 4]; 4],
    pub entity_lo_hi_mat_flags: [u32; 4],
    pub albedo_metallic: [f32; 4],
    pub roughness_emission: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub(crate) struct VisMaterialGpu {
    pub base_color_metallic: [f32; 4],
    pub emissive_roughness: [f32; 4],
    pub normal_alpha_flags: [f32; 4],
    pub tex_indices: [u32; 4],
    pub sss_color_strength: [f32; 4],
    pub coat_ior_aniso: [f32; 4],
    pub water_params: [f32; 4],
    pub vtex_params: [u32; 4],
}

impl Default for VisMaterialGpu {
    fn default() -> Self {
        Self {
            base_color_metallic: [1.0, 1.0, 1.0, 0.0],
            emissive_roughness: [0.0, 0.0, 0.0, 0.5],
            normal_alpha_flags: [1.0, 0.0, 0.0, 0.0],
            tex_indices: [0, 0, 0, 1],
            sss_color_strength: [1.0, 0.28, 0.14, 0.0],
            coat_ior_aniso: [0.0, 0.08, 0.0, 0.5],
            water_params: [0.0, 2.5, 1.2, 0.45],
            vtex_params: [u32::MAX, 0, 0, 0],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct VisPrepUniformsGpu {
    params: [u32; 4], // x = group_stride, y = num_groups, z = pass_index, w = 0 indexed / 1 single group / 2 snapshot
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct VisWriteUniformsGpu {
    view_proj: [[f32; 4]; 4],
    stride_and_flags: [u32; 4], // x = vertex_stride_floats
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct VisResolveParamsGpu {
    info: [u32; 4], // x = vertex_stride_floats, y = width, z = height, w = flags
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct VisStandaloneFrameGpu {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light_dir: [f32; 4],
    light_color: [f32; 4],
    weather_wind: [f32; 4],
    viewport: [f32; 4],
}

#[derive(PartialEq)]
pub(crate) struct VisIndexedMaterialSource {
    pub gpu: VisMaterialGpu,
    pub base_color_view: Option<wgpu::TextureView>,
    pub mr_view: Option<wgpu::TextureView>,
    pub emissive_view: Option<wgpu::TextureView>,
    pub normal_view: Option<wgpu::TextureView>,
}

const VIS_INDIRECT_PREP_WGSL: &str = r#"
struct DrawIndexedIndirect {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
};

struct VisIndirectArgs {
    vertex_count: u32,
    instance_count: u32,
    first_vertex: u32,
    first_instance: u32,
};

struct VisDrawMeta {
    first_index: u32,
    base_vertex: i32,
    instance_idx: u32,
    material_slot: u32,
};

struct PrepUniforms {
    params: vec4<u32>, // x = group_stride, y = num_groups, z = pass_index, w = 0 indexed / 1 single group / 2 snapshot
};

@group(0) @binding(0) var<uniform> prep: PrepUniforms;
@group(0) @binding(1) var<storage, read> indirect_in: array<DrawIndexedIndirect>;
@group(0) @binding(2) var<storage, read> visible_instances: array<u32>;
@group(0) @binding(3) var<storage, read> stats: array<u32, 12>;
@group(0) @binding(4) var<storage, read> group_counts: array<u32>;
@group(0) @binding(5) var<storage, read> inst_mat_slots: array<u32>;
@group(0) @binding(6) var<storage, read_write> vis_indirect_out: array<VisIndirectArgs>;
@group(0) @binding(7) var<storage, read_write> vis_draws_out: array<VisDrawMeta>;

@compute @workgroup_size(64, 1, 1)
fn cs_build_vis_indirect(@builtin(global_invocation_id) gid: vec3<u32>) {
    let g = gid.y;
    let gslot = gid.x;
    let stride = prep.params.x;
    let num_groups = prep.params.y;
    let pass_idx = prep.params.z;
    let single_group = prep.params.w == 1u;
    if g >= num_groups || gslot >= stride {
        return;
    }

    var cnt = 0u;
    if single_group {
        cnt = select(stats[9u], stats[10u], pass_idx == 1u);
    } else {
        cnt = group_counts[pass_idx * num_groups + g];
    }
    if gslot >= min(cnt, stride) {
        return;
    }

    let slot = (pass_idx * num_groups + g) * stride + gslot;
    let src = indirect_in[slot];
    var inst_idx = src.first_instance;
    if single_group {
        inst_idx = visible_instances[slot];
    }
    var mat_slot = 0u;
    if prep.params.w == 2u {
        mat_slot = visible_instances[inst_idx * 4u + 2u];
    } else if inst_idx < arrayLength(&inst_mat_slots) {
        mat_slot = inst_mat_slots[inst_idx];
    }

    vis_indirect_out[slot] = VisIndirectArgs(src.index_count, 1u, 0u, slot);
    vis_draws_out[slot] = VisDrawMeta(src.first_index, src.base_vertex, inst_idx, mat_slot);
}
"#;

const VIS_WRITE_WGSL: &str = r#"
struct VisWriteUniforms {
    view_proj: mat4x4<f32>,
    stride_and_flags: vec4<u32>, // x = vertex_stride_floats (6 or 12)
};

struct MeshletInstanceGpu {
    model0: vec4<f32>,
    model1: vec4<f32>,
    model2: vec4<f32>,
    model3: vec4<f32>,
    albedo_metallic: vec4<f32>,
    roughness_scale: vec4<f32>,
};

struct VisDrawMeta {
    first_index: u32,
    base_vertex: i32,
    instance_idx: u32,
    material_slot: u32,
};

@group(0) @binding(0) var<uniform> u: VisWriteUniforms;
@group(0) @binding(1) var<storage, read> vertices: array<f32>;
@group(0) @binding(2) var<storage, read> indices: array<u32>;
@group(0) @binding(3) var<storage, read> instances: array<MeshletInstanceGpu>;
@group(0) @binding(4) var<storage, read> vis_draws: array<VisDrawMeta>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) packed_vis_id: u32,
};

@vertex
fn vs_vis(@location(0) draw_slot: u32, @builtin(vertex_index) vid: u32) -> VsOut {
    let dmeta = vis_draws[draw_slot];
    let idx = indices[dmeta.first_index + vid];
    let stride = u.stride_and_flags.x;
    let vbase = u32(dmeta.base_vertex + i32(idx)) * stride;
    let local_pos = vec3<f32>(vertices[vbase], vertices[vbase + 1u], vertices[vbase + 2u]);
    let inst = instances[dmeta.instance_idx];
    let model = mat4x4<f32>(inst.model0, inst.model1, inst.model2, inst.model3);

    var out: VsOut;
    out.clip = u.view_proj * (model * vec4<f32>(local_pos, 1.0));
    out.packed_vis_id = ((draw_slot + 1u) << 7u) | ((vid / 3u) & 0x7Fu);
    return out;
}

@fragment
fn fs_vis(@location(0) @interpolate(flat) packed_vis_id: u32) -> @location(0) u32 {
    return packed_vis_id;
}
"#;

const VIS_COMMON_DECODE_WGSL: &str = r#"
struct VisDrawMeta {
    first_index: u32,
    base_vertex: i32,
    instance_idx: u32,
    material_slot: u32,
};

struct VisInstanceGpu {
    model: mat4x4<f32>,
    prev_model: mat4x4<f32>,
    entity_lo_hi_mat_flags: vec4<u32>,
    albedo_metallic: vec4<f32>,
    roughness_emission: vec4<f32>,
};

struct VisMaterialGpu {
    base_color_metallic: vec4<f32>,
    emissive_roughness: vec4<f32>,
    normal_alpha_flags: vec4<f32>,
    tex_indices: vec4<u32>,
    sss_color_strength: vec4<f32>,
    coat_ior_aniso: vec4<f32>,
    water_params: vec4<f32>,
    vtex_params: vec4<u32>,
};

struct VisResolveParams {
    info: vec4<u32>, // x = vertex_stride_floats, y = width, z = height, w = flags
};

struct BaryEval {
    b0: vec3<f32>,
    bx: vec3<f32>,
    by: vec3<f32>,
    front_facing: bool,
};

fn persp_bary(ndc_xy: vec2<f32>, ndc0: vec2<f32>, e1: vec2<f32>, e2: vec2<f32>, inv_det: f32, inv_w: vec3<f32>) -> vec3<f32> {
    let d = ndc_xy - ndc0;
    let u = (d.x * e2.y - d.y * e2.x) * inv_det;
    let v = (e1.x * d.y - e1.y * d.x) * inv_det;
    let w0 = 1.0 - u - v;
    let pw = vec3<f32>(w0, u, v) * inv_w;
    let sum = pw.x + pw.y + pw.z;
    return select(vec3<f32>(1.0 / 3.0), pw / sum, abs(sum) > 1.0e-9);
}

fn eval_triangle_bary(
    frag_xy: vec2<f32>,
    res: vec2<f32>,
    c0: vec4<f32>,
    c1: vec4<f32>,
    c2: vec4<f32>,
) -> BaryEval {
    let w0 = select(c0.w, 1.0e-5, abs(c0.w) < 1.0e-5);
    let w1 = select(c1.w, 1.0e-5, abs(c1.w) < 1.0e-5);
    let w2 = select(c2.w, 1.0e-5, abs(c2.w) < 1.0e-5);
    let inv_w = vec3<f32>(1.0 / w0, 1.0 / w1, 1.0 / w2);
    let ndc0 = c0.xy * inv_w.x;
    let ndc1 = c1.xy * inv_w.y;
    let ndc2 = c2.xy * inv_w.z;
    let e1 = ndc1 - ndc0;
    let e2 = ndc2 - ndc0;
    let det = e1.x * e2.y - e1.y * e2.x;
    let valid = abs(det) >= 1.0e-12;
    let inv_det = select(0.0, 1.0 / det, valid);

    let ndc_c = vec2<f32>((frag_xy.x / res.x) * 2.0 - 1.0, 1.0 - (frag_xy.y / res.y) * 2.0);
    let ndc_x = ndc_c + vec2<f32>(2.0 / res.x, 0.0);
    let ndc_y = ndc_c + vec2<f32>(0.0, -2.0 / res.y);

    var out: BaryEval;
    if valid {
        out.b0 = persp_bary(ndc_c, ndc0, e1, e2, inv_det, inv_w);
        out.bx = persp_bary(ndc_x, ndc0, e1, e2, inv_det, inv_w);
        out.by = persp_bary(ndc_y, ndc0, e1, e2, inv_det, inv_w);
    } else {
        out.b0 = vec3<f32>(1.0 / 3.0);
        out.bx = out.b0;
        out.by = out.b0;
    }
    out.front_facing = det >= 0.0;
    return out;
}

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vid << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vid & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}
"#;

const VIS_STANDALONE_RESOLVE_BODY_WGSL: &str = r#"
struct StandaloneFrame {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    weather_wind: vec4<f32>,
    viewport: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: StandaloneFrame;

@group(1) @binding(0) var vis_tex: texture_2d<u32>;
@group(1) @binding(1) var<storage, read> vertices: array<f32>;
@group(1) @binding(2) var<storage, read> indices: array<u32>;
@group(1) @binding(3) var<storage, read> vis_draws: array<VisDrawMeta>;
@group(1) @binding(4) var<storage, read> vis_instances: array<VisInstanceGpu>;
@group(1) @binding(5) var<storage, read> vis_materials: array<VisMaterialGpu>;
@group(1) @binding(6) var vis_sampler: sampler;
@group(1) @binding(8) var<storage, read> params: VisResolveParams;

fn fetch_pos(base_vert: i32, idx: u32, stride: u32) -> vec3<f32> {
    let o = u32(base_vert + i32(idx)) * stride;
    return vec3<f32>(vertices[o], vertices[o + 1u], vertices[o + 2u]);
}

fn fetch_norm(base_vert: i32, idx: u32, stride: u32) -> vec3<f32> {
    let o = u32(base_vert + i32(idx)) * stride + 3u;
    return vec3<f32>(vertices[o], vertices[o + 1u], vertices[o + 2u]);
}

fn fetch_uv(base_vert: i32, idx: u32, stride: u32) -> vec2<f32> {
    if stride < 12u {
        return vec2<f32>(0.0, 0.0);
    }
    let o = u32(base_vert + i32(idx)) * stride + 6u;
    return vec2<f32>(vertices[o], vertices[o + 1u]);
}

@fragment
fn fs_vis_standalone(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let coord = vec2<i32>(clip.xy);
    let packed = textureLoad(vis_tex, coord, 0).r;
    if packed == 0u {
        discard;
    }

    let draw_slot = (packed >> 7u) - 1u;
    let tri_id = packed & 0x7Fu;
    let dmeta = vis_draws[draw_slot];
    let inst = vis_instances[dmeta.instance_idx];
    let mat = vis_materials[dmeta.material_slot];
    let stride = params.info.x;

    let tri_base = dmeta.first_index + tri_id * 3u;
    let i0 = indices[tri_base];
    let i1 = indices[tri_base + 1u];
    let i2 = indices[tri_base + 2u];

    let p0 = fetch_pos(dmeta.base_vertex, i0, stride);
    let p1 = fetch_pos(dmeta.base_vertex, i1, stride);
    let p2 = fetch_pos(dmeta.base_vertex, i2, stride);
    let n0 = fetch_norm(dmeta.base_vertex, i0, stride);
    let n1 = fetch_norm(dmeta.base_vertex, i1, stride);
    let n2 = fetch_norm(dmeta.base_vertex, i2, stride);
    let uv0 = fetch_uv(dmeta.base_vertex, i0, stride);
    let uv1 = fetch_uv(dmeta.base_vertex, i1, stride);
    let uv2 = fetch_uv(dmeta.base_vertex, i2, stride);

    let mvp = frame.view_proj * inst.model;
    let c0 = mvp * vec4<f32>(p0, 1.0);
    let c1 = mvp * vec4<f32>(p1, 1.0);
    let c2 = mvp * vec4<f32>(p2, 1.0);

    let res = max(frame.viewport.xy, vec2<f32>(1.0));
    let bary = eval_triangle_bary(clip.xy, res, c0, c1, c2);

    let local_pos = p0 * bary.b0.x + p1 * bary.b0.y + p2 * bary.b0.z;
    let world_pos = (inst.model * vec4<f32>(local_pos, 1.0)).xyz;
    var n = normalize((inst.model * vec4<f32>(n0 * bary.b0.x + n1 * bary.b0.y + n2 * bary.b0.z, 0.0)).xyz);
    if !bary.front_facing {
        n = -n;
    }

    let uv = uv0 * bary.b0.x + uv1 * bary.b0.y + uv2 * bary.b0.z;
    let uv_dx = (uv0 * bary.bx.x + uv1 * bary.bx.y + uv2 * bary.bx.z) - uv;
    let uv_dy = (uv0 * bary.by.x + uv1 * bary.by.y + uv2 * bary.by.z) - uv;
    let base_sample = vis_sample_base_color(mat, uv, uv_dx, uv_dy);

    let v = normalize(frame.camera_pos.xyz - world_pos);
    let l = normalize(frame.light_dir.xyz);
    let h = normalize(v + l);
    let nov = max(dot(n, v), 1.0e-4);
    let nol = max(dot(n, l), 0.0);
    let noh = max(dot(n, h), 0.0);
    let voh = max(dot(v, h), 0.0);

    var albedo = inst.albedo_metallic.rgb * mat.base_color_metallic.rgb * base_sample.rgb;
    let metallic = clamp(max(inst.albedo_metallic.w, mat.base_color_metallic.w), 0.0, 1.0);
    var roughness = max(inst.roughness_emission.x * (mat.emissive_roughness.w * 2.0), 0.04);

    let wetness = clamp(frame.weather_wind.y, 0.0, 1.0);
    if wetness > 0.01 {
        albedo *= mix(1.0, 0.55, wetness * (1.0 - metallic));
        roughness = mix(roughness, 0.08, wetness * 0.8);
    }

    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let a = roughness * roughness;
    let a2 = a * a;
    let d_den = (noh * a2 - noh) * noh + 1.0;
    let D = a2 / (3.14159265 * d_den * d_den + 1.0e-7);
    let k = (roughness + 1.0) * (roughness + 1.0) * 0.125;
    let G = (nov / (nov * (1.0 - k) + k + 1.0e-7)) * (nol / (nol * (1.0 - k) + k + 1.0e-7));
    let om = clamp(1.0 - voh, 0.0, 1.0);
    let om2 = om * om;
    let F = f0 + (vec3<f32>(1.0) - f0) * (om2 * om2 * om);
    let spec = (D * G * F) / (4.0 * nov * nol + 1.0e-7);
    let diff = (vec3<f32>(1.0) - F) * (1.0 - metallic) * albedo * 0.31830988;

    let direct = (diff + spec) * frame.light_color.rgb * frame.light_dir.w * nol;
    let hemi = mix(vec3<f32>(0.12, 0.10, 0.09), vec3<f32>(0.36, 0.52, 0.82), n.y * 0.5 + 0.5);
    let hdr = direct + albedo * (1.0 - metallic * 0.85) * hemi * 0.45 + mat.emissive_roughness.rgb;
    let mapped = clamp((hdr * (2.51 * hdr + 0.03)) / (hdr * (2.43 * hdr + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(mapped, 1.0);
}
"#;

const VIS_RENDERER_RESOLVE_BODY_WGSL: &str = r#"
struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ibl_sky: vec4<f32>,
    ibl_ground: vec4<f32>,
    environment: vec4<f32>,
    previous_view_proj: mat4x4<f32>,
    viewport_jitter: vec4<f32>,
    rt_params: vec4<f32>,
    weather_params: vec4<f32>,
};

struct PointLightGpu {
    position_radius: vec4<f32>,
    color_intensity: vec4<f32>,
    direction_cone: vec4<f32>,
};

struct PointLightBlock {
    count_flags: vec4<u32>,
    shadow_mask: vec4<u32>,
    lights: array<PointLightGpu, 128>,
};

struct EnvLightGpu {
    dir_sin_half: vec4<f32>,
    flux_pad: vec4<f32>,
};

struct EnvLightBlock {
    count_pad: vec4<u32>,
    lights: array<EnvLightGpu, 8>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var<uniform> point_lights: PointLightBlock;

@group(1) @binding(0) var vis_tex: texture_2d<u32>;
@group(1) @binding(1) var<storage, read> vertices: array<f32>;
@group(1) @binding(2) var<storage, read> indices: array<u32>;
@group(1) @binding(3) var<storage, read> vis_draws: array<VisDrawMeta>;
@group(1) @binding(4) var<storage, read> vis_instances: array<VisInstanceGpu>;
@group(1) @binding(5) var<storage, read> vis_materials: array<VisMaterialGpu>;
@group(1) @binding(6) var vis_sampler: sampler;
@group(1) @binding(8) var<storage, read> params: VisResolveParams;

@group(2) @binding(0) var environment_diffuse: texture_cube<f32>;
@group(2) @binding(1) var environment_reflection: texture_cube<f32>;
@group(2) @binding(2) var environment_sampler: sampler;
@group(2) @binding(3) var brdf_lut: texture_2d<f32>;
@group(2) @binding(4) var brdf_sampler: sampler;
@group(2) @binding(5) var<uniform> env_lights: EnvLightBlock;

const PI: f32 = 3.14159265359;

fn fetch_pos(base_vert: i32, idx: u32, stride: u32) -> vec3<f32> {
    let o = u32(base_vert + i32(idx)) * stride;
    return vec3<f32>(vertices[o], vertices[o + 1u], vertices[o + 2u]);
}

fn fetch_norm(base_vert: i32, idx: u32, stride: u32) -> vec3<f32> {
    let o = u32(base_vert + i32(idx)) * stride + 3u;
    return vec3<f32>(vertices[o], vertices[o + 1u], vertices[o + 2u]);
}

fn fetch_uv(base_vert: i32, idx: u32, stride: u32) -> vec2<f32> {
    if stride < 12u {
        return vec2<f32>(0.0, 0.0);
    }
    let o = u32(base_vert + i32(idx)) * stride + 6u;
    return vec2<f32>(vertices[o], vertices[o + 1u]);
}

fn fetch_tangent(base_vert: i32, idx: u32, stride: u32) -> vec4<f32> {
    if stride < 12u {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }
    let o = u32(base_vert + i32(idx)) * stride + 8u;
    return vec4<f32>(vertices[o], vertices[o + 1u], vertices[o + 2u], vertices[o + 3u]);
}

fn D_GGX(NoH: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let d = (NoH * a2 - NoH) * NoH + 1.0;
    return a2 / (PI * d * d + 1e-7);
}

fn V_SmithGGXCorrelated(NoV: f32, NoL: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let ggx_v = NoL * sqrt(NoV * NoV * (1.0 - a2) + a2);
    let ggx_l = NoV * sqrt(NoL * NoL * (1.0 - a2) + a2);
    return 0.5 / max(ggx_v + ggx_l, 1e-7);
}

fn F_Schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    let om = clamp(1.0 - cos_theta, 0.0, 1.0);
    let om2 = om * om;
    return f0 + (vec3<f32>(1.0) - f0) * (om2 * om2 * om);
}

fn panorama_direction(dir: vec3<f32>) -> vec3<f32> {
    let c = frame.environment.x;
    let s = frame.environment.y;
    return vec3<f32>(c * dir.x - s * dir.z, dir.y, s * dir.x + c * dir.z);
}

fn world_from_panorama(dir: vec3<f32>) -> vec3<f32> {
    let c = frame.environment.x;
    let s = frame.environment.y;
    return vec3<f32>(c * dir.x + s * dir.z, dir.y, -s * dir.x + c * dir.z);
}

fn tone_map(hdr: vec3<f32>, mode_exposure: f32) -> vec3<f32> {
    let c = max(hdr, vec3<f32>(0.0)) * abs(mode_exposure);
    if mode_exposure < 0.0 {
        let a = 2.51;
        let b = 0.03;
        let d = 2.43;
        let e = 0.59;
        let f = 0.14;
        return clamp((c * (a * c + b)) / (c * (d * c + e) + f), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return c / (c + vec3<f32>(1.0));
}

fn env_radiance(position: vec3<f32>, geometric: vec3<f32>, n: vec3<f32>, v: vec3<f32>, albedo: vec3<f32>, metallic: f32, roughness: f32, screen_xy: vec2<f32>) -> vec3<f32> {
    let NoV = clamp(dot(n, v), 1.0e-4, 1.0);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let dfg = textureSampleLevel(brdf_lut, brdf_sampler, vec2<f32>(NoV, clamp(roughness, 0.01, 1.0)), 0.0).rg;
    let FssEss = f0 * dfg.x + vec3<f32>(dfg.y);
    let Ess = dfg.x + dfg.y;
    let Ems = max(1.0 - Ess, 0.0);
    let Favg = f0 + (vec3<f32>(1.0) - f0) / 21.0;
    let FmsEms = Ems * FssEss * Favg / max(vec3<f32>(1.0) - Favg * Ems, vec3<f32>(1.0e-4));
    let spec_brdf = FssEss + FmsEms;
    let kd = albedo * (1.0 - metallic) * max(vec3<f32>(1.0) - spec_brdf, vec3<f32>(0.0));

    if frame.environment.w != 0.0 {
        let irradiance = textureSampleLevel(environment_diffuse, environment_sampler, panorama_direction(n), 0.0).rgb;
        let refl_dir = reflect(-v, n);
        let smoothness = clamp(1.0 - roughness, 0.0, 1.0);
        let dom_dir = normalize(mix(n, refl_dir, smoothness * (sqrt(smoothness) + roughness)));
        let env_spec = textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(dom_dir), roughness * frame.environment.z).rgb;
        let sky = skylight_visibility(position, geometric, n, screen_xy);
        let spec_vis = specular_visibility(position, geometric, n, v, roughness, screen_xy);
        return (kd * irradiance * sky + spec_brdf * env_spec * spec_vis) * frame.ibl_sky.w;
    }

    let up = frame.ibl_sky.xyz;
    let down = frame.ibl_ground.xyz;
    let hemi = mix(down, up, n.y * 0.5 + 0.5);
    let r = reflect(-v, n);
    let spec_env = mix(down, up, r.y * 0.5 + 0.5);
    let spec_rad = spec_env * frame.ibl_sky.w * (1.0 - roughness * 0.85) * mix(0.35, 1.0, metallic);
    let diffuse_ibl = kd * hemi * frame.ibl_sky.w * skylight_visibility(position, geometric, n, screen_xy);
    let specular_ibl = spec_brdf * spec_rad * specular_visibility(position, geometric, n, v, roughness, screen_xy);
    return diffuse_ibl + specular_ibl;
}

fn eval_sss_contrib(
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    albedo: vec3<f32>,
    sss_color: vec3<f32>,
    sss_strength: f32,
    wrap: f32,
) -> vec3<f32> {
    let w = clamp(wrap, 0.05, 0.95);
    let ndl_wrap = clamp((dot(n, l) + w) / ((1.0 + w) * (1.0 + w)), 0.0, 1.0);
    let scatter_wrap = sss_color * albedo * (ndl_wrap * 0.45 / PI);
    let h_back = normalize(l + n * (0.35 + 0.45 * w));
    let v_dot_back = pow(clamp(dot(v, -h_back), 0.0, 1.0), 3.0);
    let back_trans = sss_color * (v_dot_back * 0.65);
    return (scatter_wrap + back_trans) * sss_strength;
}

struct ShadeOut {
    color: vec4<f32>,
    aux: vec4<f32>,
    hdr: vec4<f32>,
    motion: vec2<f32>,
    albedo_metallic: vec4<f32>,
};

struct FsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
};

struct TemporalOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
};

struct RestirFsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) albedo_metallic: vec4<f32>,
};

struct RestirTemporalOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
    @location(4) albedo_metallic: vec4<f32>,
};

fn resolve_shade(clip: vec4<f32>) -> ShadeOut {
    let coord = vec2<i32>(clip.xy);
    let packed = textureLoad(vis_tex, coord, 0).r;
    if packed == 0u {
        discard;
    }

    let draw_slot = (packed >> 7u) - 1u;
    let tri_id = packed & 0x7Fu;
    let dmeta = vis_draws[draw_slot];
    let inst = vis_instances[dmeta.instance_idx];
    let mat = vis_materials[dmeta.material_slot];
    let stride = params.info.x;

    let tri_base = dmeta.first_index + tri_id * 3u;
    let i0 = indices[tri_base];
    let i1 = indices[tri_base + 1u];
    let i2 = indices[tri_base + 2u];

    let p0 = fetch_pos(dmeta.base_vertex, i0, stride);
    let p1 = fetch_pos(dmeta.base_vertex, i1, stride);
    let p2 = fetch_pos(dmeta.base_vertex, i2, stride);
    let n0 = fetch_norm(dmeta.base_vertex, i0, stride);
    let n1 = fetch_norm(dmeta.base_vertex, i1, stride);
    let n2 = fetch_norm(dmeta.base_vertex, i2, stride);
    let uv0 = fetch_uv(dmeta.base_vertex, i0, stride);
    let uv1 = fetch_uv(dmeta.base_vertex, i1, stride);
    let uv2 = fetch_uv(dmeta.base_vertex, i2, stride);
    let t0 = fetch_tangent(dmeta.base_vertex, i0, stride);
    let t1 = fetch_tangent(dmeta.base_vertex, i1, stride);
    let t2 = fetch_tangent(dmeta.base_vertex, i2, stride);

    let mvp = frame.view_proj * inst.model;
    let c0 = mvp * vec4<f32>(p0, 1.0);
    let c1 = mvp * vec4<f32>(p1, 1.0);
    let c2 = mvp * vec4<f32>(p2, 1.0);
    let res = max(vec2<f32>(f32(params.info.y), f32(params.info.z)), vec2<f32>(1.0));
    let bary = eval_triangle_bary(clip.xy, res, c0, c1, c2);

    let local_pos = p0 * bary.b0.x + p1 * bary.b0.y + p2 * bary.b0.z;
    let world_pos = (inst.model * vec4<f32>(local_pos, 1.0)).xyz;
    var geometric = normalize((inst.model * vec4<f32>(n0 * bary.b0.x + n1 * bary.b0.y + n2 * bary.b0.z, 0.0)).xyz);
    if !bary.front_facing {
        geometric = -geometric;
    }

    let uv = uv0 * bary.b0.x + uv1 * bary.b0.y + uv2 * bary.b0.z;
    let uv_dx = (uv0 * bary.bx.x + uv1 * bary.bx.y + uv2 * bary.bx.z) - uv;
    let uv_dy = (uv0 * bary.by.x + uv1 * bary.by.y + uv2 * bary.by.z) - uv;

    let base_sample = vis_sample_tex(mat.tex_indices.x, uv, uv_dx, uv_dy);
    let mr = vis_sample_tex(mat.tex_indices.y, uv, uv_dx, uv_dy);
    let emissive_sample = vis_sample_tex(mat.tex_indices.z, uv, uv_dx, uv_dy);
    let encoded_normal = vis_sample_tex(mat.tex_indices.w, uv, uv_dx, uv_dy).xyz;

    var n = geometric;
    let tangent_vec = t0 * bary.b0.x + t1 * bary.b0.y + t2 * bary.b0.z;
    if abs(tangent_vec.w) > 0.5 {
        let handedness = dot(cross(inst.model[0].xyz, inst.model[1].xyz), inst.model[2].xyz);
        let t_sign = sign(tangent_vec.w) * sign(handedness);
        let world_t = (inst.model * vec4<f32>(tangent_vec.xyz, 0.0)).xyz;
        let t = world_t - geometric * dot(world_t, geometric);
        if dot(t, t) > 1.0e-12 {
            let tangent = normalize(t);
            let bitangent = cross(geometric, tangent) * t_sign;
            let local = encoded_normal * 2.0 - vec3<f32>(1.0);
            let scale = mat.normal_alpha_flags.x;
            let divisor = max(1.0, abs(scale));
            let mapped = (tangent * local.x + bitangent * local.y) * (scale / divisor)
                + geometric * (local.z / divisor);
            if dot(mapped, mapped) > 1.0e-12 {
                n = normalize(mapped);
            }
        }
    }

    let v = normalize(frame.camera_pos.xyz - world_pos);
    let l = normalize(frame.light_dir.xyz);
    let h = normalize(v + l);
    let NoV = max(dot(n, v), 0.0);
    let NoL = max(dot(n, l), 0.0);
    let NoH = max(dot(n, h), 0.0);
    let VoH = max(dot(v, h), 0.0);

    var albedo = inst.albedo_metallic.rgb * mat.base_color_metallic.rgb * base_sample.rgb;
    var metallic = clamp(max(inst.albedo_metallic.w, mat.base_color_metallic.w) * mr.b, 0.0, 1.0);
    var roughness = max(inst.roughness_emission.x * (mat.emissive_roughness.w * 2.0) * mr.g, 0.04);

    let wetness = clamp(frame.weather_params.y, 0.0, 1.0);
    var coat_strength = mat.coat_ior_aniso.x;
    var coat_roughness = max(mat.coat_ior_aniso.y, 0.02);
    if wetness > 0.001 {
        let up_wet = smoothstep(0.25, 0.82, n.y);
        let porous = 1.0 - metallic;
        albedo *= mix(1.0, mix(0.76, 0.52, up_wet), wetness * porous);
        roughness = mix(roughness, mix(0.42, 0.06, up_wet), wetness * 0.75);
        coat_strength = max(coat_strength, wetness * 0.85 * up_wet);
        coat_roughness = min(coat_roughness, 0.03);
    }
    let snow_cov = clamp(frame.weather_params.z, 0.0, 1.0);
    if snow_cov > 0.001 {
        let snow_mask = smoothstep(0.52, 0.86, n.y) * snow_cov;
        albedo = mix(albedo, vec3<f32>(0.91, 0.94, 0.98), snow_mask);
        metallic = mix(metallic, 0.0, snow_mask);
        roughness = mix(roughness, 0.48, snow_mask);
    }

    let custom_ior = mat.coat_ior_aniso.z;
    var f0_dielectric = 0.04;
    if custom_ior > 1.0 {
        let r0 = (custom_ior - 1.0) / (custom_ior + 1.0);
        f0_dielectric = clamp(r0 * r0, 0.005, 0.5);
    }
    let f0 = mix(vec3<f32>(f0_dielectric), albedo, metallic);
    let D = D_GGX(NoH, roughness);
    let V = V_SmithGGXCorrelated(NoV, NoL, roughness);
    let F = F_Schlick(VoH, f0);
    let spec = D * V * F;
    let kd = (vec3<f32>(1.0) - F) * (1.0 - metallic);
    let diffuse = kd * albedo / PI;
    let radiance = frame.light_color.xyz * frame.light_dir.w;
    let sss_str = mat.sss_color_strength.w;
    var direct = vec3<f32>(0.0);
    if frame.light_dir.w != 0.0 {
        let sun_vis = select(0.0, sun_visibility(world_pos, geometric, l, clip.xy), NoL > 0.0 || sss_str > 0.001);
        if NoL > 0.0 {
            var base_brdf = diffuse + spec;
            if coat_strength > 0.001 {
                let D_c = D_GGX(NoH, coat_roughness);
                let V_c = V_SmithGGXCorrelated(NoV, NoL, coat_roughness);
                let F_c = F_Schlick(VoH, vec3<f32>(0.04)).x * coat_strength;
                base_brdf = base_brdf * (1.0 - F_c) + vec3<f32>(D_c * V_c * F_c);
            }
            direct = base_brdf * radiance * NoL * sun_vis;
        }
        if sss_str > 0.001 {
            direct += eval_sss_contrib(n, v, l, albedo, mat.sss_color_strength.rgb, sss_str, mat.coat_ior_aniso.w) * radiance * max(sun_vis, 0.25);
        }
    }

    let light_count = min(point_lights.count_flags.x, 128u);
    for (var li = 0u; li < light_count; li += 1u) {
        let pl = point_lights.lights[li];
        let to_light = pl.position_radius.xyz - world_pos;
        let dist_sq = dot(to_light, to_light);
        let radius = pl.position_radius.w;
        if dist_sq >= radius * radius || dist_sq < 1.0e-6 {
            continue;
        }
        let dist = sqrt(dist_sq);
        let l_p = to_light / dist;
        let NoL_p = max(dot(n, l_p), 0.0);
        if NoL_p <= 0.0 && sss_str <= 0.001 {
            continue;
        }
        var cone_atten = 1.0;
        let outer_cos = pl.direction_cone.w;
        if outer_cos > -0.999 {
            let cos_theta = dot(-l_p, normalize(pl.direction_cone.xyz));
            if cos_theta <= outer_cos {
                continue;
            }
            cone_atten = smoothstep(outer_cos, min(outer_cos + 0.12, 0.999), cos_theta);
        }
        let ratio = dist / radius;
        let r2 = ratio * ratio;
        let window = max(1.0 - r2 * r2, 0.0);
        let atten = (window * window) / max(dist_sq, 0.001) * cone_atten;
        let rad_p = pl.color_intensity.rgb * pl.color_intensity.w * atten;
        if NoL_p > 0.0 {
            let h_p = normalize(v + l_p);
            let NoH_p = max(dot(n, h_p), 0.0);
            let VoH_p = max(dot(v, h_p), 0.0);
            let D_p = D_GGX(NoH_p, roughness);
            let V_p = V_SmithGGXCorrelated(NoV, NoL_p, roughness);
            let F_p = F_Schlick(VoH_p, f0);
            let spec_p = D_p * V_p * F_p;
            let kd_p = (vec3<f32>(1.0) - F_p) * (1.0 - metallic);
            direct += (kd_p * albedo / PI + spec_p) * rad_p * NoL_p;
        }
    }

    let ibl = env_radiance(world_pos, geometric, n, v, albedo, metallic, roughness, clip.xy);
    let emission = (inst.roughness_emission.yzw + mat.emissive_roughness.rgb) * emissive_sample.rgb;
    let color = direct + ibl + emission;
    let mapped = tone_map(color, frame.ibl_ground.w);

    var out: ShadeOut;
    out.color = vec4<f32>(mapped, 1.0);
    out.aux = vec4<f32>(n * 0.5 + 0.5, roughness);
    out.hdr = vec4<f32>(color, 1.0);
    out.motion = vec2<f32>(0.0);
    out.albedo_metallic = vec4<f32>(clamp(albedo, vec3<f32>(0.0), vec3<f32>(1.0)), clamp(metallic, 0.0, 1.0));

    let history_valid = (inst.entity_lo_hi_mat_flags.w & 1u) != 0u;
    let prev_clip = frame.previous_view_proj * (inst.prev_model * vec4<f32>(local_pos, 1.0));
    if history_valid && prev_clip.w > 1.0e-4 {
        let prev_ndc = prev_clip.xy / prev_clip.w;
        let prev_px = (prev_ndc * vec2<f32>(0.5, -0.5) + 0.5) * frame.viewport_jitter.xy;
        let cur_px = clip.xy - frame.viewport_jitter.zw;
        out.motion = clamp(prev_px - cur_px, vec2<f32>(-65504.0), vec2<f32>(65504.0));
        out.hdr.a = clamp(prev_clip.w, 0.0, 65504.0);
    } else {
        out.hdr.a = 0.0;
    }
    return out;
}

@fragment
fn fs_main(@builtin(position) clip: vec4<f32>) -> FsOut {
    let s = resolve_shade(clip);
    return FsOut(s.color, s.aux);
}

@fragment
fn fs_temporal(@builtin(position) clip: vec4<f32>) -> TemporalOut {
    let s = resolve_shade(clip);
    return TemporalOut(s.color, s.aux, s.hdr, s.motion);
}

@fragment
fn fs_main_restir(@builtin(position) clip: vec4<f32>) -> RestirFsOut {
    let s = resolve_shade(clip);
    return RestirFsOut(s.color, s.aux, s.albedo_metallic);
}

@fragment
fn fs_temporal_restir(@builtin(position) clip: vec4<f32>) -> RestirTemporalOut {
    let s = resolve_shade(clip);
    return RestirTemporalOut(s.color, s.aux, s.hdr, s.motion, s.albedo_metallic);
}
"#;

fn build_standalone_resolve_wgsl(hardware_bindless: bool) -> String {
    if hardware_bindless {
        format!(
            "enable wgpu_binding_array;\n\
            {VIS_COMMON_DECODE_WGSL}\n\
            @group(1) @binding(7) var vis_textures: binding_array<texture_2d<f32>, {MAX_VIS_TEXTURES}>;\n\
            fn vis_sample_base_color(mat: VisMaterialGpu, uv: vec2<f32>, uv_dx: vec2<f32>, uv_dy: vec2<f32>) -> vec4<f32> {{\n\
                return textureSampleGrad(vis_textures[mat.tex_indices.x], vis_sampler, uv, uv_dx, uv_dy);\n\
            }}\n\
            {VIS_STANDALONE_RESOLVE_BODY_WGSL}"
        )
    } else {
        format!(
            "{VIS_COMMON_DECODE_WGSL}\n\
            @group(1) @binding(7) var vis_texture_fallback: texture_2d<f32>;\n\
            fn vis_sample_base_color(mat: VisMaterialGpu, uv: vec2<f32>, uv_dx: vec2<f32>, uv_dy: vec2<f32>) -> vec4<f32> {{\n\
                let _unused = mat.tex_indices.x;\n\
                return textureSampleGrad(vis_texture_fallback, vis_sampler, uv, uv_dx, uv_dy);\n\
            }}\n\
            {VIS_STANDALONE_RESOLVE_BODY_WGSL}"
        )
    }
}

fn build_renderer_resolve_wgsl(hardware_bindless: bool, has_ray_shadows: bool) -> String {
    let mut header = String::new();
    if has_ray_shadows {
        header.push_str("enable wgpu_ray_query;\n");
    }
    if hardware_bindless {
        header.push_str("enable wgpu_binding_array;\n");
    }
    let tex_decl = if hardware_bindless {
        format!(
            "@group(1) @binding(7) var vis_textures: binding_array<texture_2d<f32>, {MAX_VIS_TEXTURES}>;\n\
            fn vis_sample_tex(slot: u32, uv: vec2<f32>, uv_dx: vec2<f32>, uv_dy: vec2<f32>) -> vec4<f32> {{\n\
                return textureSampleGrad(vis_textures[slot], vis_sampler, uv, uv_dx, uv_dy);\n\
            }}\n"
        )
    } else {
        "@group(1) @binding(7) var vis_texture_fallback: texture_2d<f32>;\n\
        fn vis_sample_tex(slot: u32, uv: vec2<f32>, uv_dx: vec2<f32>, uv_dy: vec2<f32>) -> vec4<f32> {{\n\
            let _unused = slot;\n\
            return textureSampleGrad(vis_texture_fallback, vis_sampler, uv, uv_dx, uv_dy);\n\
        }}\n"
        .to_string()
    };
    let rt_src = if has_ray_shadows {
        crate::ray_shadows::traced_sun_visibility_source(true)
    } else {
        SUN_VISIBILITY.to_string()
    };
    format!(
        "{header}{VIS_COMMON_DECODE_WGSL}\n{VIS_RENDERER_RESOLVE_BODY_WGSL}\n{tex_decl}\n{rt_src}"
    )
}

fn supports_vis_bindless(device: &wgpu::Device) -> bool {
    let req = wgpu::Features::TEXTURE_BINDING_ARRAY
        | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING;
    let limits = device.limits();
    device.features().contains(req)
        && limits.max_binding_array_elements_per_shader_stage >= MAX_VIS_TEXTURES
        && limits.max_sampled_textures_per_shader_stage >= MAX_VIS_TEXTURES
}

fn create_vis_targets(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let w = width.max(1);
    let h = height.max(1);
    let vis_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-visbuffer-r32u"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R32Uint,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let vis_view = vis_tex.create_view(&Default::default());
    (vis_tex, vis_view)
}

fn create_vis_prep_bgl_and_pipe(device: &wgpu::Device) -> (wgpu::BindGroupLayout, wgpu::ComputePipeline) {
    let storage_ro = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let storage_rw = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: false },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("aether-vis-prep-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            storage_ro(1),
            storage_ro(2),
            storage_ro(3),
            storage_ro(4),
            storage_ro(5),
            storage_rw(6),
            storage_rw(7),
        ],
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("aether-vis-prep-wgsl"),
        source: wgpu::ShaderSource::Wgsl(VIS_INDIRECT_PREP_WGSL.into()),
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("aether-vis-prep-pl"),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    let pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
        label: Some("aether-vis-prep-pipe"),
        layout: Some(&pl),
        module: &shader,
        entry_point: Some("cs_build_vis_indirect"),
        compilation_options: Default::default(),
        cache: None,
    });
    (bgl, pipe)
}

fn create_vis_write_bgl_and_pipes(
    device: &wgpu::Device,
) -> (wgpu::BindGroupLayout, wgpu::RenderPipeline, wgpu::RenderPipeline) {
    let storage_ro = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("aether-vis-write-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            storage_ro(1),
            storage_ro(2),
            storage_ro(3),
            storage_ro(4),
        ],
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("aether-vis-write-wgsl"),
        source: wgpu::ShaderSource::Wgsl(VIS_WRITE_WGSL.into()),
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("aether-vis-write-pl"),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    let slot_attrs = [wgpu::VertexAttribute {
        offset: 0,
        shader_location: 0,
        format: wgpu::VertexFormat::Uint32,
    }];
    let make_pipe = |label: &str, cull_mode: Option<wgpu::Face>| {
        device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_vis"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 4,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &slot_attrs,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_vis"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::R32Uint,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode,
                front_face: wgpu::FrontFace::Ccw,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
    };
    (
        bgl,
        make_pipe("aether-vis-write-cull", Some(wgpu::Face::Back)),
        make_pipe("aether-vis-write-ds", None),
    )
}

fn create_vis_resolve_data_bgl(device: &wgpu::Device, hardware_bindless: bool) -> wgpu::BindGroupLayout {
    let storage_ro = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("aether-vis-resolve-data-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            storage_ro(1),
            storage_ro(2),
            storage_ro(3),
            storage_ro(4),
            storage_ro(5),
            wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: if hardware_bindless {
                    std::num::NonZeroU32::new(MAX_VIS_TEXTURES)
                } else {
                    None
                },
            },
            storage_ro(8),
        ],
    })
}

fn create_solid_rgba_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    rgba: [u8; 4],
    srgb: bool,
) -> (wgpu::Texture, wgpu::TextureView) {
    let format = if srgb {
        wgpu::TextureFormat::Rgba8UnormSrgb
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let view = tex.create_view(&Default::default());
    (tex, view)
}

fn upload_rgba_2d_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> (wgpu::Texture, wgpu::TextureView) {
    let w = w.max(1);
    let h = h.max(1);
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    let view = tex.create_view(&Default::default());
    (tex, view)
}

/// Standalone 2-Pass Hi-Z + `R32Uint` Visibility Buffer Engine (works on DX12, Vulkan, and fallback).
pub struct VisBufferEngine {
    cull_pass1_pipeline: wgpu::ComputePipeline,
    cull_pass2_pipeline: wgpu::ComputePipeline,
    prep_pass2_pipeline: wgpu::ComputePipeline,
    prep_pass2_bg: wgpu::BindGroup,
    cull_bind_group: wgpu::BindGroup,
    cull_uniform_buf: wgpu::Buffer,
    vis_prep_pipeline: wgpu::ComputePipeline,
    vis_prep_p1_bg: wgpu::BindGroup,
    vis_prep_p2_bg: wgpu::BindGroup,
    vis_write_pipeline: wgpu::RenderPipeline,
    vis_write_bg: wgpu::BindGroup,
    vis_write_u_buf: wgpu::Buffer,
    vis_resolve_pipeline: wgpu::RenderPipeline,
    vis_resolve_frame_bg: wgpu::BindGroup,
    vis_resolve_data_bg: wgpu::BindGroup,
    vis_resolve_frame_buf: wgpu::Buffer,
    vis_draw_id_lut: wgpu::Buffer,
    vis_indirect_buf: wgpu::Buffer,
    pass2_dispatch_buf: wgpu::Buffer,
    stats_buf: wgpu::Buffer,
    stats_readback_buf: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
    vis_instance_buf: wgpu::Buffer,
    vis_tex: wgpu::Texture,
    color_tex: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    hiz: HizPyramid,
    hiz_copy_bg: wgpu::BindGroup,
    prev_vp: Cell<Option<Mat4>>,
    meshlet_count: u32,
    instance_count: u32,
    max_draws: u32,
    width: u32,
    height: u32,
    tracked_vram_bytes: u64,
    last_stats: VisBufferStats,
}

impl VisBufferEngine {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        dag: &MeshletDag,
        uvs: Option<&[[f32; 2]]>,
        instances: &[MeshletInstanceGpu],
        inst_material_slots: &[u32],
        materials: &[VisMaterialDesc],
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        if dag.meshlets.is_empty() || instances.is_empty() {
            return Err(RenderError::Geometry("VisBufferEngine requires non-empty DAG and instances"));
        }
        let width = width.max(1);
        let height = height.max(1);
        let meshlet_count = dag.meshlets.len() as u32;
        let instance_count = instances.len() as u32;
        let max_draws = (dag.lod0_meshlets.max(1) * instance_count).clamp(1, 262_144);
        let occluded_cap = u64::from(meshlet_count)
            .saturating_mul(u64::from(instance_count))
            .clamp(1, 1_048_576);

        let (vertex_stride_floats, vertex_buf, vertex_bytes) = if let Some(uv_slice) = uvs {
            if uv_slice.len() != dag.vertices.len() {
                return Err(RenderError::Geometry("UV count must match DAG vertex count"));
            }
            let draw_verts: Vec<DrawVertex> = dag
                .vertices
                .iter()
                .zip(uv_slice.iter())
                .map(|(&v, &uv)| DrawVertex {
                    vertex: v,
                    uv,
                    tangent: [0.0; 4],
                })
                .collect();
            let bytes = (draw_verts.len() * std::mem::size_of::<DrawVertex>()) as u64;
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-vis-vb-48"),
                contents: cast_slice(&draw_verts),
                usage: wgpu::BufferUsages::STORAGE,
            });
            (12u32, buf, bytes)
        } else {
            let bytes = (dag.vertices.len() * std::mem::size_of::<Vertex>()) as u64;
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-vis-vb-24"),
                contents: cast_slice(&dag.vertices),
                usage: wgpu::BufferUsages::STORAGE,
            });
            (6u32, buf, bytes)
        };

        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vis-ib"),
            contents: cast_slice(&dag.indices),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let meshlet_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vis-meshlets"),
            contents: cast_slice(&dag.meshlets),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let instance_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vis-insts"),
            contents: cast_slice(instances),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let vis_instances_cpu: Vec<VisInstanceGpu> = instances
            .iter()
            .enumerate()
            .map(|(i, inst)| {
                let mat_slot = inst_material_slots.get(i).copied().unwrap_or(0);
                VisInstanceGpu {
                    model: inst.model,
                    prev_model: inst.model,
                    entity_lo_hi_mat_flags: [(i + 1) as u32, 0, mat_slot, 0],
                    albedo_metallic: inst.albedo_metallic,
                    roughness_emission: [inst.roughness_scale[0], 0.0, 0.0, 0.0],
                }
            })
            .collect();
        let vis_instance_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vis-resolve-insts"),
            contents: cast_slice(&vis_instances_cpu),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let mat_slots_cpu: Vec<u32> = (0..instance_count as usize)
            .map(|i| inst_material_slots.get(i).copied().unwrap_or(0))
            .collect();
        let inst_mat_slots_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vis-inst-mats"),
            contents: cast_slice(&mat_slots_cpu),
            usage: wgpu::BufferUsages::STORAGE,
        });

        let indirect_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-indirect"),
            size: u64::from(max_draws) * 2 * 20,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT,
            mapped_at_creation: false,
        });
        let visible_instances_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-visible-insts"),
            size: u64::from(max_draws) * 2 * 4,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let occluded_list_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-occluded"),
            size: occluded_cap * 4,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let pass2_dispatch_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-p2-dispatch"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT,
            mapped_at_creation: false,
        });
        let stats_size = std::mem::size_of::<MeshletCullStats>() as u64;
        let stats_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-stats"),
            size: stats_size,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let stats_readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-stats-rb"),
            size: stats_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let group_counts_dummy = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-gcounts-dummy"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let cull_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-cull-u"),
            size: std::mem::size_of::<CullUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let total_slots = max_draws * 2;
        let vis_indirect_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-draw-indirect"),
            size: u64::from(total_slots) * std::mem::size_of::<VisIndirectArgsGpu>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT,
            mapped_at_creation: false,
        });
        let vis_draws_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-draws"),
            size: u64::from(total_slots) * std::mem::size_of::<VisDrawMetaGpu>() as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let draw_ids: Vec<u32> = (0..total_slots).collect();
        let vis_draw_id_lut = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vis-draw-id-lut"),
            contents: cast_slice(&draw_ids),
            usage: wgpu::BufferUsages::VERTEX,
        });

        let (vis_tex, vis_view) = create_vis_targets(device, width, height);
        let color_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-vis-color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&Default::default());
        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-vis-depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&Default::default());

        let hiz = HizPyramid::new(device, width, height);
        let hiz_copy_bg = hiz.make_copy_bg(device, &depth_view);

        let cull_bgl = create_cull_bgl(device);
        let cull_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-vis-cull-bg"),
            layout: &cull_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: cull_uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: meshlet_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: instance_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: indirect_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: visible_instances_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: stats_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&hiz.full_view) },
                wgpu::BindGroupEntry { binding: 7, resource: group_counts_dummy.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 8, resource: occluded_list_buf.as_entire_binding() },
            ],
        });
        let cull_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-vis-cull-wgsl"),
            source: wgpu::ShaderSource::Wgsl(MESHLET_CULL_WGSL.into()),
        });
        let cull_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-vis-cull-pl"),
            bind_group_layouts: &[Some(&cull_bgl)],
            immediate_size: 0,
        });
        let cull_pass1_pipeline = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-vis-cull-p1"),
            layout: Some(&cull_pl),
            module: &cull_shader,
            entry_point: Some("cs_cull_pass1"),
            compilation_options: Default::default(),
            cache: None,
        });
        let cull_pass2_pipeline = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-vis-cull-p2"),
            layout: Some(&cull_pl),
            module: &cull_shader,
            entry_point: Some("cs_cull_pass2"),
            compilation_options: Default::default(),
            cache: None,
        });
        let (prep_pass2_pipeline, prep_pass2_bg) =
            create_prep_pass2_pipeline(device, &stats_buf, &pass2_dispatch_buf, &occluded_list_buf);
        let _ = CS_PREPARE_PASS2_WGSL;

        let (vis_prep_bgl, vis_prep_pipeline) = create_vis_prep_bgl_and_pipe(device);
        let make_prep_bg = |pass_idx: u32| {
            let u_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-vis-prep-u"),
                contents: bytes_of(&VisPrepUniformsGpu {
                    params: [max_draws, 1, pass_idx, 1],
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-vis-prep-bg"),
                layout: &vis_prep_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: u_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: indirect_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: visible_instances_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: stats_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: group_counts_dummy.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: inst_mat_slots_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: vis_indirect_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 7, resource: vis_draws_buf.as_entire_binding() },
                ],
            })
        };
        let vis_prep_p1_bg = make_prep_bg(0);
        let vis_prep_p2_bg = make_prep_bg(1);

        let vis_write_u_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-write-u"),
            size: std::mem::size_of::<VisWriteUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (vis_write_bgl, vis_write_pipeline, _) = create_vis_write_bgl_and_pipes(device);
        let vis_write_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-vis-write-bg"),
            layout: &vis_write_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: vis_write_u_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: vertex_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: index_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: instance_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: vis_draws_buf.as_entire_binding() },
            ],
        });

        // Build materials + textures for standalone resolve
        let (_white_tex, white_view) = create_solid_rgba_view(device, queue, "aether-vis-white", [255, 255, 255, 255], true);
        let mut owned_views: Vec<(wgpu::Texture, wgpu::TextureView)> = Vec::new();
        let mut gpu_mats: Vec<VisMaterialGpu> = Vec::with_capacity(materials.len().max(1));
        if materials.is_empty() {
            gpu_mats.push(VisMaterialGpu::default());
        } else {
            for (idx, m) in materials.iter().enumerate() {
                let tex_slot = if let Some((tw, th, rgba)) = &m.base_color_rgba {
                    let slot = (owned_views.len() + 1) as u32;
                    owned_views.push(upload_rgba_2d_view(device, queue, "aether-vis-mat-tex", *tw, *th, rgba));
                    slot.min(MAX_VIS_TEXTURES - 1)
                } else {
                    0
                };
                let _ = idx;
                gpu_mats.push(VisMaterialGpu {
                    base_color_metallic: [m.base_color[0], m.base_color[1], m.base_color[2], m.metallic],
                    emissive_roughness: [m.emissive[0], m.emissive[1], m.emissive[2], m.roughness],
                    normal_alpha_flags: [m.normal_scale, m.alpha_cutoff, 0.0, 0.0],
                    tex_indices: [tex_slot, 0, 0, 0],
                    vtex_params: [m.vtex_id.unwrap_or(u32::MAX), 0, 0, 0],
                    ..Default::default()
                });
            }
        }
        let vis_materials_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vis-mats"),
            contents: cast_slice(&gpu_mats),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let vis_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-vis-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let vis_resolve_params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vis-resolve-params"),
            contents: bytes_of(&VisResolveParamsGpu {
                info: [vertex_stride_floats, width, height, 0],
            }),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let vis_resolve_frame_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-resolve-frame"),
            size: std::mem::size_of::<VisStandaloneFrameGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let hardware_bindless = supports_vis_bindless(device);
        let vis_resolve_frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-vis-resolve-frame-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let vis_resolve_frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-vis-resolve-frame-bg"),
            layout: &vis_resolve_frame_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: vis_resolve_frame_buf.as_entire_binding(),
            }],
        });

        let vis_resolve_data_bgl = create_vis_resolve_data_bgl(device, hardware_bindless);
        let vis_resolve_data_bg = if hardware_bindless {
            let mut view_refs: Vec<&wgpu::TextureView> = Vec::with_capacity(MAX_VIS_TEXTURES as usize);
            view_refs.push(&white_view);
            for (_, v) in &owned_views {
                if view_refs.len() < MAX_VIS_TEXTURES as usize {
                    view_refs.push(v);
                }
            }
            while view_refs.len() < MAX_VIS_TEXTURES as usize {
                view_refs.push(&white_view);
            }
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-vis-resolve-data-bg"),
                layout: &vis_resolve_data_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&vis_view) },
                    wgpu::BindGroupEntry { binding: 1, resource: vertex_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: index_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: vis_draws_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: vis_instance_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: vis_materials_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&vis_sampler) },
                    wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureViewArray(&view_refs) },
                    wgpu::BindGroupEntry { binding: 8, resource: vis_resolve_params_buf.as_entire_binding() },
                ],
            })
        } else {
            let fallback_view = owned_views.first().map_or(&white_view, |(_, v)| v);
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-vis-resolve-data-bg-fb"),
                layout: &vis_resolve_data_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&vis_view) },
                    wgpu::BindGroupEntry { binding: 1, resource: vertex_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: index_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: vis_draws_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: vis_instance_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: vis_materials_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&vis_sampler) },
                    wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(fallback_view) },
                    wgpu::BindGroupEntry { binding: 8, resource: vis_resolve_params_buf.as_entire_binding() },
                ],
            })
        };

        let resolve_wgsl = build_standalone_resolve_wgsl(hardware_bindless);
        let resolve_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-vis-resolve-wgsl"),
            source: wgpu::ShaderSource::Wgsl(resolve_wgsl.into()),
        });
        let resolve_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-vis-resolve-pl"),
            bind_group_layouts: &[Some(&vis_resolve_frame_bgl), Some(&vis_resolve_data_bgl)],
            immediate_size: 0,
        });
        let vis_resolve_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-vis-resolve-pipe"),
            layout: Some(&resolve_pl),
            vertex: wgpu::VertexState {
                module: &resolve_shader,
                entry_point: Some("vs_fullscreen"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &resolve_shader,
                entry_point: Some("fs_vis_standalone"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let tracked_vram_bytes = vertex_bytes
            + (dag.indices.len() * std::mem::size_of::<u32>()) as u64
            + (dag.meshlets.len() * std::mem::size_of::<crate::meshlet::MeshletGpu>()) as u64
            + u64::from(total_slots) * (20 + 16 + 16 + 8)
            + u64::from(width) * u64::from(height) * 12;

        Ok(Self {
            cull_pass1_pipeline,
            cull_pass2_pipeline,
            prep_pass2_pipeline,
            prep_pass2_bg,
            cull_bind_group,
            cull_uniform_buf,
            vis_prep_pipeline,
            vis_prep_p1_bg,
            vis_prep_p2_bg,
            vis_write_pipeline,
            vis_write_bg,
            vis_write_u_buf,
            vis_resolve_pipeline,
            vis_resolve_frame_bg,
            vis_resolve_data_bg,
            vis_resolve_frame_buf,
            vis_draw_id_lut,
            vis_indirect_buf,
            pass2_dispatch_buf,
            stats_buf,
            stats_readback_buf,
            instance_buf,
            vis_instance_buf,
            vis_tex,
            color_tex,
            color_view,
            depth_view,
            hiz,
            hiz_copy_bg,
            prev_vp: Cell::new(None),
            meshlet_count,
            instance_count,
            max_draws,
            width,
            height,
            tracked_vram_bytes,
            last_stats: VisBufferStats::default(),
        })
    }

    pub fn reset_hiz(&self) {
        self.prev_vp.set(None);
    }

    pub fn update_instances(
        &self,
        queue: &wgpu::Queue,
        instances: &[MeshletInstanceGpu],
        inst_material_slots: &[u32],
    ) {
        let count = instances.len().min(self.instance_count as usize);
        if count == 0 {
            return;
        }
        queue.write_buffer(&self.instance_buf, 0, cast_slice(&instances[..count]));
        let vis_insts: Vec<VisInstanceGpu> = instances[..count]
            .iter()
            .enumerate()
            .map(|(i, inst)| {
                let mat_slot = inst_material_slots.get(i).copied().unwrap_or(0);
                VisInstanceGpu {
                    model: inst.model,
                    prev_model: inst.model,
                    entity_lo_hi_mat_flags: [(i + 1) as u32, 0, mat_slot, 0],
                    albedo_metallic: inst.albedo_metallic,
                    roughness_emission: [inst.roughness_scale[0], 0.0, 0.0, 0.0],
                }
            })
            .collect();
        queue.write_buffer(&self.vis_instance_buf, 0, cast_slice(&vis_insts));
    }

    pub fn stats(&self) -> VisBufferStats {
        self.last_stats
    }

    fn readback_cull_stats(&self, device: &wgpu::Device) -> Result<MeshletCullStats, RenderError> {
        let slice = self.stats_readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?
            .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
        let data = slice
            .get_mapped_range()
            .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
        let s: MeshletCullStats = *bytemuck::from_bytes(&data);
        drop(data);
        self.stats_readback_buf.unmap();
        Ok(s)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_2pass(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: Camera,
        light: Light,
        pixel_error_threshold: f32,
        weather_wind: [f32; 4],
        vertex_stride_floats: u32,
    ) -> Result<VisBufferStats, RenderError> {
        let aspect = self.width as f32 / self.height.max(1) as f32;
        let (vp, eye) = camera.view_proj(aspect);
        let proj_scale =
            0.5 * self.height as f32 / (camera.fovy_deg.to_radians() * 0.5).tan().max(1e-4);
        let (prev_vp, hiz_en) = match self.prev_vp.get() {
            Some(p) => (p, 1.0),
            None => (vp, 0.0),
        };

        let cull_u = CullUniformsGpu {
            view_proj: vp.to_cols_array_2d(),
            prev_view_proj: prev_vp.to_cols_array_2d(),
            frustum_planes: extract_frustum_planes(vp),
            camera_pos_fov_scale: [eye.x, eye.y, eye.z, proj_scale],
            params: [pixel_error_threshold.max(0.1), camera.znear.max(0.01), 1.0, 1.0],
            hiz_params: [
                hiz_en,
                self.hiz.width as f32,
                self.hiz.height as f32,
                self.hiz.mip_count.saturating_sub(1) as f32,
            ],
            counts: [self.meshlet_count, self.instance_count, self.max_draws, 0],
        };
        let write_u = VisWriteUniformsGpu {
            view_proj: vp.to_cols_array_2d(),
            stride_and_flags: [vertex_stride_floats, 0, 0, 0],
        };
        let ldir = Vec3::from_array(light.direction).normalize_or_zero();
        let frame_u = VisStandaloneFrameGpu {
            view_proj: vp.to_cols_array_2d(),
            camera_pos: [eye.x, eye.y, eye.z, 1.0],
            light_dir: [ldir.x, ldir.y, ldir.z, light.intensity],
            light_color: [light.color[0], light.color[1], light.color[2], 1.0],
            weather_wind,
            viewport: [self.width as f32, self.height as f32, 0.0, 0.0],
        };
        let zero_stats = MeshletCullStats::default();
        queue.write_buffer(&self.cull_uniform_buf, 0, bytes_of(&cull_u));
        queue.write_buffer(&self.vis_write_u_buf, 0, bytes_of(&write_u));
        queue.write_buffer(&self.vis_resolve_frame_buf, 0, bytes_of(&frame_u));
        queue.write_buffer(&self.stats_buf, 0, bytes_of(&zero_stats));

        let clear_color = wgpu::Color { r: 0.22, g: 0.36, b: 0.58, a: 1.0 };
        let vis_view = self.vis_tex.create_view(&Default::default());
        let has_mdi = device.features().contains(wgpu::Features::MULTI_DRAW_INDIRECT_COUNT);

        let cull_stats = if has_mdi {
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-vis-2pass"),
            });
            {
                let mut cpass = enc.begin_compute_pass(&Default::default());
                cpass.set_pipeline(&self.cull_pass1_pipeline);
                cpass.set_bind_group(0, &self.cull_bind_group, &[]);
                cpass.dispatch_workgroups((self.meshlet_count * self.instance_count).div_ceil(64), 1, 1);

                cpass.set_pipeline(&self.vis_prep_pipeline);
                cpass.set_bind_group(0, &self.vis_prep_p1_bg, &[]);
                cpass.dispatch_workgroups(self.max_draws.div_ceil(64), 1, 1);
            }
            {
                let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("aether-vis-write-p1"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &vis_view,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth_view,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                rpass.set_pipeline(&self.vis_write_pipeline);
                rpass.set_bind_group(0, &self.vis_write_bg, &[]);
                rpass.set_vertex_buffer(0, self.vis_draw_id_lut.slice(..));
                rpass.multi_draw_indirect_count(&self.vis_indirect_buf, 0, &self.stats_buf, 36, self.max_draws);
            }
            self.hiz.build(&mut enc, &self.hiz_copy_bg);
            {
                let mut cpass = enc.begin_compute_pass(&Default::default());
                cpass.set_pipeline(&self.prep_pass2_pipeline);
                cpass.set_bind_group(0, &self.prep_pass2_bg, &[]);
                cpass.dispatch_workgroups(1, 1, 1);

                cpass.set_pipeline(&self.cull_pass2_pipeline);
                cpass.set_bind_group(0, &self.cull_bind_group, &[]);
                cpass.dispatch_workgroups_indirect(&self.pass2_dispatch_buf, 0);

                cpass.set_pipeline(&self.vis_prep_pipeline);
                cpass.set_bind_group(0, &self.vis_prep_p2_bg, &[]);
                cpass.dispatch_workgroups(self.max_draws.div_ceil(64), 1, 1);
            }
            {
                let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("aether-vis-write-p2"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &vis_view,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth_view,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                rpass.set_pipeline(&self.vis_write_pipeline);
                rpass.set_bind_group(0, &self.vis_write_bg, &[]);
                rpass.set_vertex_buffer(0, self.vis_draw_id_lut.slice(..));
                rpass.multi_draw_indirect_count(
                    &self.vis_indirect_buf,
                    u64::from(self.max_draws) * 16,
                    &self.stats_buf,
                    40,
                    self.max_draws,
                );
            }
            self.hiz.build(&mut enc, &self.hiz_copy_bg);
            {
                let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("aether-vis-resolve"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.color_view,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear_color), store: wgpu::StoreOp::Store },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: None,
                    ..Default::default()
                });
                rpass.set_pipeline(&self.vis_resolve_pipeline);
                rpass.set_bind_group(0, &self.vis_resolve_frame_bg, &[]);
                rpass.set_bind_group(1, &self.vis_resolve_data_bg, &[]);
                rpass.draw(0..3, 0..1);
            }
            enc.copy_buffer_to_buffer(
                &self.stats_buf,
                0,
                &self.stats_readback_buf,
                0,
                std::mem::size_of::<MeshletCullStats>() as u64,
            );
            queue.submit(Some(enc.finish()));
            self.readback_cull_stats(device)?
        } else {
            let mut enc1 = device.create_command_encoder(&Default::default());
            {
                let mut cpass = enc1.begin_compute_pass(&Default::default());
                cpass.set_pipeline(&self.cull_pass1_pipeline);
                cpass.set_bind_group(0, &self.cull_bind_group, &[]);
                cpass.dispatch_workgroups((self.meshlet_count * self.instance_count).div_ceil(64), 1, 1);

                cpass.set_pipeline(&self.vis_prep_pipeline);
                cpass.set_bind_group(0, &self.vis_prep_p1_bg, &[]);
                cpass.dispatch_workgroups(self.max_draws.div_ceil(64), 1, 1);
            }
            enc1.copy_buffer_to_buffer(
                &self.stats_buf,
                0,
                &self.stats_readback_buf,
                0,
                std::mem::size_of::<MeshletCullStats>() as u64,
            );
            queue.submit(Some(enc1.finish()));
            let s1 = self.readback_cull_stats(device)?;
            let p1_count = s1.pass1_visible().min(self.max_draws);

            let mut enc2 = device.create_command_encoder(&Default::default());
            {
                let mut rpass = enc2.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("aether-vis-write-p1-fb"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &vis_view,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth_view,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                rpass.set_pipeline(&self.vis_write_pipeline);
                rpass.set_bind_group(0, &self.vis_write_bg, &[]);
                rpass.set_vertex_buffer(0, self.vis_draw_id_lut.slice(..));
                for slot in 0..p1_count {
                    rpass.draw_indirect(&self.vis_indirect_buf, u64::from(slot) * 16);
                }
            }
            self.hiz.build(&mut enc2, &self.hiz_copy_bg);
            {
                let mut cpass = enc2.begin_compute_pass(&Default::default());
                cpass.set_pipeline(&self.prep_pass2_pipeline);
                cpass.set_bind_group(0, &self.prep_pass2_bg, &[]);
                cpass.dispatch_workgroups(1, 1, 1);

                cpass.set_pipeline(&self.cull_pass2_pipeline);
                cpass.set_bind_group(0, &self.cull_bind_group, &[]);
                cpass.dispatch_workgroups_indirect(&self.pass2_dispatch_buf, 0);

                cpass.set_pipeline(&self.vis_prep_pipeline);
                cpass.set_bind_group(0, &self.vis_prep_p2_bg, &[]);
                cpass.dispatch_workgroups(self.max_draws.div_ceil(64), 1, 1);
            }
            enc2.copy_buffer_to_buffer(
                &self.stats_buf,
                0,
                &self.stats_readback_buf,
                0,
                std::mem::size_of::<MeshletCullStats>() as u64,
            );
            queue.submit(Some(enc2.finish()));
            let s2 = self.readback_cull_stats(device)?;
            let p2_count = s2.pass2_visible().min(self.max_draws);

            let mut enc3 = device.create_command_encoder(&Default::default());
            {
                let mut rpass = enc3.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("aether-vis-write-p2-fb"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &vis_view,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth_view,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                rpass.set_pipeline(&self.vis_write_pipeline);
                rpass.set_bind_group(0, &self.vis_write_bg, &[]);
                rpass.set_vertex_buffer(0, self.vis_draw_id_lut.slice(..));
                for slot in 0..p2_count {
                    rpass.draw_indirect(&self.vis_indirect_buf, u64::from(self.max_draws + slot) * 16);
                }
            }
            self.hiz.build(&mut enc3, &self.hiz_copy_bg);
            {
                let mut rpass = enc3.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("aether-vis-resolve-fb"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.color_view,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear_color), store: wgpu::StoreOp::Store },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: None,
                    ..Default::default()
                });
                rpass.set_pipeline(&self.vis_resolve_pipeline);
                rpass.set_bind_group(0, &self.vis_resolve_frame_bg, &[]);
                rpass.set_bind_group(1, &self.vis_resolve_data_bg, &[]);
                rpass.draw(0..3, 0..1);
            }
            queue.submit(Some(enc3.finish()));
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            s2
        };

        self.prev_vp.set(Some(vp));
        let stats = VisBufferStats {
            pass1_visible: cull_stats.pass1_visible(),
            pass2_visible: cull_stats.pass2_visible(),
            pass1_occluded: cull_stats.pass1_occluded(),
            occlusion_culled: cull_stats.occlusion_culled,
            visible_meshlets: cull_stats.visible_meshlets,
            visible_triangles: cull_stats.visible_triangles,
            lod0_drawn: cull_stats.lod0_drawn,
            lod_coarse_drawn: cull_stats.lod_coarse_drawn,
            non_zero_vis_pixels: 0,
            tracked_vram_bytes: self.tracked_vram_bytes,
        };
        self.last_stats = stats;
        Ok(stats)
    }

    pub fn readback_vis_ids(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Vec<u32>, RenderError> {
        let bytes_per_row = (self.width * 4).div_ceil(256) * 256;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-id-rb"),
            size: u64::from(bytes_per_row) * u64::from(self.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            self.vis_tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?
            .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
        let mut out = Vec::with_capacity((self.width * self.height) as usize);
        for row in 0..self.height as usize {
            let start = row * bytes_per_row as usize;
            let row_bytes = &mapped[start..start + (self.width * 4) as usize];
            out.extend_from_slice(cast_slice(row_bytes));
        }
        drop(mapped);
        buf.unmap();
        Ok(out)
    }

    pub fn capture_rgba(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Vec<u8>, RenderError> {
        let bytes_per_row = (self.width * 4).div_ceil(256) * 256;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-rgba-rb"),
            size: u64::from(bytes_per_row) * u64::from(self.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            self.color_tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?
            .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
        let mut out = Vec::with_capacity((self.width * self.height * 4) as usize);
        for row in 0..self.height as usize {
            let start = row * bytes_per_row as usize;
            out.extend_from_slice(&mapped[start..start + (self.width * 4) as usize]);
        }
        drop(mapped);
        buf.unmap();
        Ok(out)
    }
}

/// Integrated `Renderer` Visibility Buffer Pass working with `MicroMeshSceneGpu` + `PbrGpu` MRTs.
pub(crate) struct VisBufferPass {
    hardware_bindless: bool,
    vis_tex: wgpu::Texture,
    vis_view: wgpu::TextureView,
    width: u32,
    height: u32,
    vis_prep_bgl: wgpu::BindGroupLayout,
    vis_prep_pipeline: wgpu::ComputePipeline,
    vis_prep_p1_bg: Option<wgpu::BindGroup>,
    vis_prep_p2_bg: Option<wgpu::BindGroup>,
    vis_write_bgl: wgpu::BindGroupLayout,
    vis_write_pipe_cull: wgpu::RenderPipeline,
    vis_write_pipe_ds: wgpu::RenderPipeline,
    vis_write_u_buf: wgpu::Buffer,
    vis_write_bg: Option<wgpu::BindGroup>,
    vis_draw_id_lut: Option<wgpu::Buffer>,
    vis_indirect_buf: Option<wgpu::Buffer>,
    vis_draws_buf: Option<wgpu::Buffer>,
    vis_instances_buf: wgpu::Buffer,
    vis_instance_cap: u32,
    inst_mat_slots_buf: wgpu::Buffer,
    snapshot_materials: Vec<VisIndexedMaterialSource>,
    vis_materials_buf: wgpu::Buffer,
    vis_sampler: wgpu::Sampler,
    vis_resolve_params_buf: wgpu::Buffer,
    vis_resolve_data_bgl: wgpu::BindGroupLayout,
    vis_resolve_data_bg: Option<wgpu::BindGroup>,
    resolve_shader: wgpu::ShaderModule,
    resolve_pl: wgpu::PipelineLayout,
    resolve_pipes: HashMap<(bool, bool), wgpu::RenderPipeline>,
    texture_views: Vec<wgpu::TextureView>,
    bound_mm_ptr: usize,
    bound_total_slots: u32,
    prev_models: HashMap<u64, [[f32; 4]; 4]>,
    last_stats: VisBufferStats,
}

impl VisBufferPass {
    pub fn new(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        frame_bgl: &wgpu::BindGroupLayout,
        environment_layout: &wgpu::BindGroupLayout,
        ray_shadows: Option<&RayShadows>,
        material_gpu: &MaterialGpu,
    ) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let hardware_bindless = supports_vis_bindless(device);
        let (vis_tex, vis_view) = create_vis_targets(device, width, height);
        let (vis_prep_bgl, vis_prep_pipeline) = create_vis_prep_bgl_and_pipe(device);
        let (vis_write_bgl, vis_write_pipe_cull, vis_write_pipe_ds) =
            create_vis_write_bgl_and_pipes(device);
        let vis_write_u_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-pass-write-u"),
            size: std::mem::size_of::<VisWriteUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vis_instance_cap = 256u32;
        let vis_instances_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-pass-insts"),
            size: u64::from(vis_instance_cap) * std::mem::size_of::<VisInstanceGpu>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let inst_mat_slots_cap = 256u32;
        let inst_mat_slots_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vis-pass-inst-mats"),
            size: u64::from(inst_mat_slots_cap) * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vis_materials_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vis-pass-mats"),
            contents: bytes_of(&VisMaterialGpu::default()),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let vis_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-vis-pass-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 16,
            ..Default::default()
        });
        let vis_resolve_params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vis-pass-resolve-params"),
            contents: bytes_of(&VisResolveParamsGpu {
                info: [12, width, height, 0],
            }),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let vis_resolve_data_bgl = create_vis_resolve_data_bgl(device, hardware_bindless);

        let mut bgls = vec![
            Some(frame_bgl),
            Some(&vis_resolve_data_bgl),
            Some(environment_layout),
        ];
        if let Some(rs) = ray_shadows {
            bgls.push(Some(&rs.layout));
        }
        let resolve_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-vis-pass-resolve-pl"),
            bind_group_layouts: &bgls,
            immediate_size: 0,
        });
        let resolve_src = build_renderer_resolve_wgsl(hardware_bindless, ray_shadows.is_some());
        let resolve_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-vis-pass-resolve-wgsl"),
            source: wgpu::ShaderSource::Wgsl(resolve_src.into()),
        });
        let texture_views = vec![
            material_gpu.white_view().clone(),
            material_gpu.neutral_normal().clone(),
        ];

        Self {
            hardware_bindless,
            vis_tex,
            vis_view,
            width,
            height,
            vis_prep_bgl,
            vis_prep_pipeline,
            vis_prep_p1_bg: None,
            vis_prep_p2_bg: None,
            vis_write_bgl,
            vis_write_pipe_cull,
            vis_write_pipe_ds,
            vis_write_u_buf,
            vis_write_bg: None,
            vis_draw_id_lut: None,
            vis_indirect_buf: None,
            vis_draws_buf: None,
            vis_instances_buf,
            vis_instance_cap,
            inst_mat_slots_buf,
            snapshot_materials: Vec::new(),
            vis_materials_buf,
            vis_sampler,
            vis_resolve_params_buf,
            vis_resolve_data_bgl,
            vis_resolve_data_bg: None,
            resolve_shader,
            resolve_pl,
            resolve_pipes: HashMap::new(),
            texture_views,
            bound_mm_ptr: 0,
            bound_total_slots: 0,
            prev_models: HashMap::new(),
            last_stats: VisBufferStats::default(),
        }
    }

    pub fn resize(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
        let (vis_tex, vis_view) = create_vis_targets(device, self.width, self.height);
        self.vis_tex = vis_tex;
        self.vis_view = vis_view;
        queue.write_buffer(
            &self.vis_resolve_params_buf,
            0,
            bytes_of(&VisResolveParamsGpu {
                info: [12, self.width, self.height, 0],
            }),
        );
        self.vis_resolve_data_bg = None;
    }

    pub fn invalidate_scene_binding(&mut self) {
        self.bound_mm_ptr = 0;
        self.vis_prep_p1_bg = None;
        self.vis_prep_p2_bg = None;
        self.vis_write_bg = None;
        self.vis_resolve_data_bg = None;
    }

    pub fn reset_history(&mut self) {
        self.prev_models.clear();
    }

    pub fn tracked_vram_bytes(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height) * 4
            + u64::from(self.bound_total_slots) * (16 + 16 + 4)
            + u64::from(self.vis_instance_cap) * std::mem::size_of::<VisInstanceGpu>() as u64
    }

    pub fn stats(&self) -> VisBufferStats {
        let mut s = self.last_stats;
        s.tracked_vram_bytes = self.tracked_vram_bytes();
        s
    }

    pub fn sync_materials(
        &mut self,
        device: &wgpu::Device,
        material_gpu: &MaterialGpu,
        sources: &[VisIndexedMaterialSource],
    ) {
        self.snapshot_materials.clear();
        self.upload_materials(device, material_gpu, sources);
        let mat_slots: Vec<u32> = (0..sources.len().max(1) as u32).collect();
        self.inst_mat_slots_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vis-pass-inst-mats"),
            contents: cast_slice(&mat_slots),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
    }

    pub fn sync_snapshot_materials(
        &mut self,
        device: &wgpu::Device,
        material_gpu: &MaterialGpu,
        sources: Vec<VisIndexedMaterialSource>,
    ) {
        if self.snapshot_materials != sources {
            self.upload_materials(device, material_gpu, &sources);
            self.snapshot_materials = sources;
        }
    }

    fn upload_materials(
        &mut self,
        device: &wgpu::Device,
        material_gpu: &MaterialGpu,
        sources: &[VisIndexedMaterialSource],
    ) {
        self.texture_views.clear();
        self.texture_views.push(material_gpu.white_view().clone());
        self.texture_views.push(material_gpu.neutral_normal().clone());

        let mut gpu_mats = Vec::with_capacity(sources.len().max(1));
        if sources.is_empty() {
            gpu_mats.push(VisMaterialGpu::default());
        } else {
            for src in sources {
                let mut m = src.gpu;
                let mut push_view = |v: &Option<wgpu::TextureView>, default_slot: u32| -> u32 {
                    if let Some(view) = v {
                        if self.texture_views.len() < MAX_VIS_TEXTURES as usize {
                            let slot = self.texture_views.len() as u32;
                            self.texture_views.push(view.clone());
                            return slot;
                        }
                    }
                    default_slot
                };
                m.tex_indices[0] = push_view(&src.base_color_view, 0);
                m.tex_indices[1] = push_view(&src.mr_view, 0);
                m.tex_indices[2] = push_view(&src.emissive_view, 0);
                m.tex_indices[3] = push_view(&src.normal_view, 1);
                gpu_mats.push(m);
            }
        }
        self.vis_materials_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vis-pass-mats"),
            contents: cast_slice(&gpu_mats),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        self.bound_mm_ptr = 0;
        self.vis_resolve_data_bg = None;
    }

    pub fn ensure_bound_to_micromesh(&mut self, device: &wgpu::Device, mm: &MicroMeshSceneGpu) {
        let mm_ptr = mm as *const MicroMeshSceneGpu as usize;
        let num_groups = mm.groups.len().max(1) as u32;
        let total_slots = num_groups.saturating_mul(mm.group_stride).saturating_mul(2).max(1);
        if self.bound_mm_ptr == mm_ptr
            && self.bound_total_slots >= total_slots
            && self.vis_resolve_data_bg.is_some()
        {
            return;
        }
        if self.bound_total_slots < total_slots || self.vis_indirect_buf.is_none() {
            let draw_ids: Vec<u32> = (0..total_slots).collect();
            self.vis_draw_id_lut = Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-vis-pass-draw-id-lut"),
                contents: cast_slice(&draw_ids),
                usage: wgpu::BufferUsages::VERTEX,
            }));
            self.vis_indirect_buf = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-vis-pass-indirect"),
                size: u64::from(total_slots) * std::mem::size_of::<VisIndirectArgsGpu>() as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT,
                mapped_at_creation: false,
            }));
            self.vis_draws_buf = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-vis-pass-draws"),
                size: u64::from(total_slots) * std::mem::size_of::<VisDrawMetaGpu>() as u64,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }));
            self.bound_total_slots = total_slots;
        }

        let vis_indirect = self.vis_indirect_buf.as_ref().expect("vis_indirect");
        let vis_draws = self.vis_draws_buf.as_ref().expect("vis_draws");
        let make_prep_bg = |pass_idx: u32| {
            let u_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-vis-pass-prep-u"),
                contents: bytes_of(&VisPrepUniformsGpu {
                    params: [
                        mm.group_stride,
                        num_groups,
                        pass_idx,
                        if mm.shared_geometry { 2 } else { 0 },
                    ],
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-vis-pass-prep-bg"),
                layout: &self.vis_prep_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: u_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: mm.indirect_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: mm.visible_instances_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: mm.stats_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: mm.group_counts_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: self.inst_mat_slots_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: vis_indirect.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 7, resource: vis_draws.as_entire_binding() },
                ],
            })
        };
        self.vis_prep_p1_bg = Some(make_prep_bg(0));
        self.vis_prep_p2_bg = Some(make_prep_bg(1));

        self.vis_write_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-vis-pass-write-bg"),
            layout: &self.vis_write_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.vis_write_u_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: mm.vertex_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: mm.index_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: mm.instance_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: vis_draws.as_entire_binding() },
            ],
        }));

        self.vis_resolve_data_bg = Some(if self.hardware_bindless {
            let pad_view = &self.texture_views[0];
            let mut refs: Vec<&wgpu::TextureView> = Vec::with_capacity(MAX_VIS_TEXTURES as usize);
            for v in self.texture_views.iter().take(MAX_VIS_TEXTURES as usize) {
                refs.push(v);
            }
            while refs.len() < MAX_VIS_TEXTURES as usize {
                refs.push(pad_view);
            }
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-vis-pass-resolve-bg"),
                layout: &self.vis_resolve_data_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&self.vis_view) },
                    wgpu::BindGroupEntry { binding: 1, resource: mm.vertex_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: mm.index_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: vis_draws.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: self.vis_instances_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: self.vis_materials_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&self.vis_sampler) },
                    wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureViewArray(&refs) },
                    wgpu::BindGroupEntry { binding: 8, resource: self.vis_resolve_params_buf.as_entire_binding() },
                ],
            })
        } else {
            let fb_view = self.texture_views.get(2).unwrap_or(&self.texture_views[0]);
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-vis-pass-resolve-bg-fb"),
                layout: &self.vis_resolve_data_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&self.vis_view) },
                    wgpu::BindGroupEntry { binding: 1, resource: mm.vertex_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: mm.index_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 3, resource: vis_draws.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: self.vis_instances_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: self.vis_materials_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&self.vis_sampler) },
                    wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(fb_view) },
                    wgpu::BindGroupEntry { binding: 8, resource: self.vis_resolve_params_buf.as_entire_binding() },
                ],
            })
        });
        self.bound_mm_ptr = mm_ptr;
    }

    pub fn upload_instances(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        vp: Mat4,
        instances: &[crate::pbr::InstanceGpu],
        object_ids: &[u64],
    ) {
        if instances.is_empty() {
            return;
        }
        if instances.len() as u32 > self.vis_instance_cap {
            let cap = (instances.len() as u32).next_power_of_two();
            self.vis_instances_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-vis-pass-insts"),
                size: u64::from(cap) * std::mem::size_of::<VisInstanceGpu>() as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.vis_instance_cap = cap;
            self.vis_resolve_data_bg = None;
        }
        let vis_insts: Vec<VisInstanceGpu> = instances
            .iter()
            .enumerate()
            .map(|(i, inst)| {
                let oid = object_ids.get(i).copied().unwrap_or((i + 1) as u64);
                let (prev_model, hist_flag) = match self.prev_models.get(&oid) {
                    Some(&pm) => (pm, 1u32),
                    None => (inst.model, 0u32),
                };
                self.prev_models.insert(oid, inst.model);
                VisInstanceGpu {
                    model: inst.model,
                    prev_model,
                    entity_lo_hi_mat_flags: [oid as u32, (oid >> 32) as u32, 0, hist_flag],
                    albedo_metallic: inst.albedo_metallic,
                    roughness_emission: inst.roughness_pad,
                }
            })
            .collect();
        queue.write_buffer(&self.vis_instances_buf, 0, cast_slice(&vis_insts));
        queue.write_buffer(
            &self.vis_write_u_buf,
            0,
            bytes_of(&VisWriteUniformsGpu {
                view_proj: vp.to_cols_array_2d(),
                stride_and_flags: [12, 0, 0, 0],
            }),
        );
    }

    pub fn prepare_indirect(&self, encoder: &mut wgpu::CommandEncoder, mm: &MicroMeshSceneGpu, pass2: bool) {
        let bg = if pass2 {
            self.vis_prep_p2_bg.as_ref()
        } else {
            self.vis_prep_p1_bg.as_ref()
        };
        let Some(bg) = bg else { return; };
        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some(if pass2 { "aether-vis-prep-p2" } else { "aether-vis-prep-p1" }),
            timestamp_writes: None,
        });
        cpass.set_pipeline(&self.vis_prep_pipeline);
        cpass.set_bind_group(0, bg, &[]);
        cpass.dispatch_workgroups(mm.group_stride.div_ceil(64), mm.groups.len().max(1) as u32, 1);
    }

    pub fn write_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        mm: &MicroMeshSceneGpu,
        depth_view: &wgpu::TextureView,
        pass2: bool,
    ) {
        let (Some(write_bg), Some(lut), Some(vis_indirect)) = (
            self.vis_write_bg.as_ref(),
            self.vis_draw_id_lut.as_ref(),
            self.vis_indirect_buf.as_ref(),
        ) else {
            return;
        };
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(if pass2 { "aether-vis-write-p2" } else { "aether-vis-write-p1" }),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.vis_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if pass2 {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    },
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: if pass2 {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(1.0)
                    },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            ..Default::default()
        });
        rpass.set_bind_group(0, write_bg, &[]);
        rpass.set_vertex_buffer(0, lut.slice(..));
        let num_groups = mm.groups.len();
        let pass_group_base = if pass2 { num_groups } else { 0 };
        let mut cur_ds = None;
        for (g, group) in mm.groups.iter().enumerate() {
            // Skip translucent and alpha-cutout geometry in the opaque Visibility Buffer pass
            // so cutout holes neither overwrite opaque IDs nor pollute Hi-Z as false occluders.
            if group.alpha_blend || group.alpha_masked {
                continue;
            }
            if cur_ds != Some(group.double_sided) {
                rpass.set_pipeline(if group.double_sided {
                    &self.vis_write_pipe_ds
                } else {
                    &self.vis_write_pipe_cull
                });
                cur_ds = Some(group.double_sided);
            }
            let indirect_offset =
                ((pass_group_base + g) as u64) * u64::from(mm.group_stride) * 16;
            let count_offset = ((pass_group_base + g) as u64) * 4;
            rpass.multi_draw_indirect_count(
                vis_indirect,
                indirect_offset,
                &mm.group_counts_buf,
                count_offset,
                mm.group_stride,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn resolve_pass(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        targets: &[Option<wgpu::RenderPassColorAttachment<'_>>],
        frame_bg: &wgpu::BindGroup,
        env_bg: &wgpu::BindGroup,
        ray_shadows_bg: Option<&wgpu::BindGroup>,
        temporal: bool,
        mrt_albedo: bool,
    ) {
        let Some(data_bg) = self.vis_resolve_data_bg.as_ref() else {
            return;
        };
        let key = (temporal, mrt_albedo);
        let pipe = self.resolve_pipes.entry(key).or_insert_with(|| {
            let target = |format| {
                Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })
            };
            let mut color_targets = vec![
                target(wgpu::TextureFormat::Rgba8UnormSrgb),
                target(wgpu::TextureFormat::Rgba8Unorm),
            ];
            if temporal {
                color_targets.extend([target(HDR_FORMAT), target(MOTION_FORMAT)]);
            }
            if mrt_albedo {
                color_targets.push(target(HDR_FORMAT));
            }
            let fs_entry = match (temporal, mrt_albedo) {
                (false, false) => "fs_main",
                (true, false) => "fs_temporal",
                (false, true) => "fs_main_restir",
                (true, true) => "fs_temporal_restir",
            };
            device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
                label: Some("aether-vis-pass-resolve-pipe"),
                layout: Some(&self.resolve_pl),
                vertex: wgpu::VertexState {
                    module: &self.resolve_shader,
                    entry_point: Some("vs_fullscreen"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.resolve_shader,
                    entry_point: Some(fs_entry),
                    targets: &color_targets,
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        });

        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aether-vis-resolve-mrt"),
            color_attachments: targets,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            ..Default::default()
        });
        rpass.set_pipeline(pipe);
        rpass.set_bind_group(0, frame_bg, &[]);
        rpass.set_bind_group(1, data_bg, &[]);
        rpass.set_bind_group(2, env_bg, &[]);
        if let Some(rs_bg) = ray_shadows_bg {
            rpass.set_bind_group(3, rs_bg, &[]);
        }
        rpass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meshlet::{build_meshlet_dag, generate_displaced_icosphere, MAX_MESHLET_TRIANGLES};

    #[test]
    fn gpu_visbuffer_2pass_dag_lod_and_barycentric_resolve_dx12_and_vulkan() {
        for (backend_name, backend) in [
            ("DX12", wgpu::Backends::DX12),
            ("VULKAN", wgpu::Backends::VULKAN),
        ] {
            let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(backend));
            let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: None,
                apply_limit_buckets: false,
            })) else {
                continue;
            };
            let adapter_features = adapter.features();
            let adapter_limits = adapter.limits();
            let mut limits = wgpu::Limits::default();
            let bindless_req = wgpu::Features::TEXTURE_BINDING_ARRAY
                | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING;
            let has_bindless = adapter_features.contains(bindless_req)
                && adapter_limits.max_binding_array_elements_per_shader_stage >= MAX_VIS_TEXTURES
                && adapter_limits.max_sampled_textures_per_shader_stage >= MAX_VIS_TEXTURES;
            let bindless_feat = if has_bindless {
                limits.max_binding_array_elements_per_shader_stage = 2048.min(adapter_limits.max_binding_array_elements_per_shader_stage);
                limits.max_sampled_textures_per_shader_stage = 2048.min(adapter_limits.max_sampled_textures_per_shader_stage);
                limits.max_non_sampler_bindings = 4096.min(adapter_limits.max_non_sampler_bindings);
                limits.max_bindings_per_bind_group = 2048.min(adapter_limits.max_bindings_per_bind_group);
                bindless_req | (adapter_features & wgpu::Features::PARTIALLY_BOUND_BINDING_ARRAY)
            } else {
                wgpu::Features::empty()
            };
            let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("visbuffer-test"),
                required_features: (adapter_features & wgpu::Features::MULTI_DRAW_INDIRECT_COUNT) | bindless_feat,
                required_limits: limits,
                ..Default::default()
            }))
            .expect("device");

            let (verts, indices) = generate_displaced_icosphere(32, 64, 1.0, 0.06);
            let dag = build_meshlet_dag(&verts, &indices, 5);
            let uvs: Vec<[f32; 2]> = dag
                .vertices
                .iter()
                .map(|v| {
                    let p = Vec3::from_array(v.position).normalize_or_zero();
                    [p.x * 0.5 + 0.5, p.y * 0.5 + 0.5]
                })
                .collect();

            // Checkerboard sRGB texture to exercise analytic uv_dx/uv_dy + barycentric resolve.
            let tw = 64u32;
            let th = 64u32;
            let mut checker = Vec::with_capacity((tw * th * 4) as usize);
            for y in 0..th {
                for x in 0..tw {
                    let even = ((x / 8) ^ (y / 8)) & 1 == 0;
                    if even {
                        checker.extend_from_slice(&[240, 120, 40, 255]);
                    } else {
                        checker.extend_from_slice(&[40, 180, 230, 255]);
                    }
                }
            }
            let mats = [
                VisMaterialDesc {
                    base_color: [1.0, 1.0, 1.0, 1.0],
                    roughness: 0.4,
                    base_color_rgba: Some((tw, th, checker)),
                    ..Default::default()
                },
                VisMaterialDesc {
                    base_color: [0.2, 0.85, 0.35, 1.0],
                    roughness: 0.55,
                    ..Default::default()
                },
            ];
            let insts = [
                // Near LOD0 textured sphere
                MeshletInstanceGpu::from_instance(
                    &crate::MeshInstance::dielectric([-1.3, 0.0, -4.0], 1.1, [1.0, 1.0, 1.0], 0.4),
                    1.0,
                    0.0,
                ),
                // Far coarse LOD sphere
                MeshletInstanceGpu::from_instance(
                    &crate::MeshInstance::dielectric([8.0, 0.0, -110.0], 1.5, [0.9, 0.9, 0.9], 0.5),
                    1.0,
                    0.0,
                ),
            ];
            let mut engine = VisBufferEngine::new(
                &device,
                &queue,
                &dag,
                Some(&uvs),
                &insts,
                &[0, 1],
                &mats,
                640,
                360,
            )
            .expect("VisBufferEngine");
            let cam = Camera {
                eye: [0.0, 0.2, 2.0],
                target: [0.0, 0.0, -10.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 50.0,
                znear: 0.1,
                zfar: 200.0,
            };

            let stats = engine
                .render_2pass(&device, &queue, cam, Light::default(), 1.5, [0.0; 4], 12)
                .expect("render_2pass");
            assert!(stats.visible_meshlets > 0, "[{backend_name}] must draw visible meshlets");
            assert!(
                stats.lod0_drawn > 0 && stats.lod_coarse_drawn > 0,
                "[{backend_name}] VisBuffer must select LOD0 near & coarse far: {stats:?}"
            );

            let vis_ids = engine.readback_vis_ids(&device, &queue).expect("readback_vis_ids");
            let mut non_zero = 0usize;
            let mut distinct_slots = std::collections::HashSet::new();
            for &packed in &vis_ids {
                if packed != 0 {
                    non_zero += 1;
                    let draw_slot = (packed >> 7) - 1;
                    let local_tri_id = packed & 0x7F;
                    assert!(
                        (local_tri_id as usize) < MAX_MESHLET_TRIANGLES,
                        "[{backend_name}] decoded local_tri_id {local_tri_id} out of range"
                    );
                    distinct_slots.insert(draw_slot);
                }
            }
            assert!(non_zero > 1000, "[{backend_name}] expected >1000 VisBuffer pixels, got {non_zero}");
            assert!(
                distinct_slots.len() >= 2,
                "[{backend_name}] expected multiple distinct draw_slots in R32Uint VisBuffer"
            );

            let rgba = engine.capture_rgba(&device, &queue).expect("capture_rgba");
            let mut warm_px = 0usize;
            let mut cool_px = 0usize;
            for p in rgba.as_chunks::<4>().0 {
                if p[0] > p[2].saturating_add(15) && p[0] > 40 {
                    warm_px += 1;
                }
                if p[2] > p[0].saturating_add(15) && p[2] > 40 {
                    cool_px += 1;
                }
            }
            assert!(
                warm_px > 50 && cool_px > 50,
                "[{backend_name}] checkerboard textured VisBuffer resolve must produce both warm ({warm_px}) and cool ({cool_px}) pixels"
            );
        }
    }
}
