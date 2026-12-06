//! Aether MicroMesh — Virtualized Micropolygon Meshlet DAG & GPU Compute Culling Engine.
//!
//! Designed to beat Nanite across PC (DX12/Vulkan), Mac (Metal), Xbox, PlayStation, and Switch:
//! - Hardware-aligned meshlet clusters (<= 64 vertices, <= 124 triangles)
//! - Bottom-up monotonic Cluster LOD DAG with pop-free continuous screen-space error cut
//! - Tight bounding spheres + normal-cone backface culling
//! - Procedural micro-displacement with analytical normal recomputation
//! - GPU compute culling (`meshlet_cull.wgsl`) -> compacted `DrawIndexedIndirect` buffer
//! - Real GPU indirect rasterization + exact GPU culling telemetry

use crate::pso::PsoDeviceExt;
use crate::{pbr::DrawVertex, Camera, Light, MeshInstance, RenderError, Vertex};
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::{Mat4, Vec3};
use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::sync::Arc;
use wgpu::util::DeviceExt;

pub const MAX_MESHLET_VERTICES: usize = 64;
pub const MAX_MESHLET_TRIANGLES: usize = 124;

pub(crate) const MESHLET_CULL_WGSL: &str = include_str!("meshlet_cull.wgsl");

pub(crate) const CS_PREPARE_PASS2_WGSL: &str = r#"
struct CullStatsRead {
    data: array<u32, 12>,
};

struct DispatchIndirectArgs {
    x: u32,
    y: u32,
    z: u32,
    max_occ: u32,
};

@group(0) @binding(0) var<storage, read> stats: CullStatsRead;
@group(0) @binding(1) var<storage, read_write> dispatch_args: DispatchIndirectArgs;
@group(0) @binding(2) var<storage, read> occluded_list: array<u32>;

@compute @workgroup_size(1, 1, 1)
fn cs_prepare_pass2() {
    let occ = min(stats.data[11u], arrayLength(&occluded_list));
    dispatch_args.x = min((occ + 63u) / 64u, 65535u);
    dispatch_args.y = 1u;
    dispatch_args.z = 1u;
    dispatch_args.max_occ = occ;
}
"#;

const HIZ_COPY_WGSL: &str = r#"
@group(0) @binding(0) var src_depth: texture_depth_2d;
@group(0) @binding(1) var dst_hiz: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8, 1)
fn cs_hiz_copy(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dst_dims = textureDimensions(dst_hiz);
    if gid.x >= dst_dims.x || gid.y >= dst_dims.y {
        return;
    }
    let src_dims = textureDimensions(src_depth);
    let sx = min(gid.x, src_dims.x - 1u);
    let sy = min(gid.y, src_dims.y - 1u);
    let d = textureLoad(src_depth, vec2<i32>(i32(sx), i32(sy)), 0);
    textureStore(dst_hiz, vec2<i32>(i32(gid.x), i32(gid.y)), vec4<f32>(d, 0.0, 0.0, 0.0));
}
"#;

const HIZ_DOWNSAMPLE_WGSL: &str = r#"
@group(0) @binding(0) var src_mip: texture_2d<f32>;
@group(0) @binding(1) var dst_mip: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8, 1)
fn cs_hiz_downsample(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dst_dims = textureDimensions(dst_mip);
    if gid.x >= dst_dims.x || gid.y >= dst_dims.y {
        return;
    }
    let src_dims = vec2<i32>(textureDimensions(src_mip));
    let src_max = max(src_dims - vec2<i32>(1, 1), vec2<i32>(0, 0));
    let base = vec2<i32>(i32(gid.x * 2u), i32(gid.y * 2u));

    let d00 = textureLoad(src_mip, clamp(base + vec2<i32>(0, 0), vec2<i32>(0), src_max), 0).r;
    let d10 = textureLoad(src_mip, clamp(base + vec2<i32>(1, 0), vec2<i32>(0), src_max), 0).r;
    let d01 = textureLoad(src_mip, clamp(base + vec2<i32>(0, 1), vec2<i32>(0), src_max), 0).r;
    let d11 = textureLoad(src_mip, clamp(base + vec2<i32>(1, 1), vec2<i32>(0), src_max), 0).r;
    var m = max(max(d00, d10), max(d01, d11));

    // Conservative extra taps on odd-sized source dimensions so no texel is ever skipped.
    let odd_x = (src_dims.x & 1) != 0 && (i32(gid.x) == i32(dst_dims.x) - 1);
    let odd_y = (src_dims.y & 1) != 0 && (i32(gid.y) == i32(dst_dims.y) - 1);
    if odd_x {
        let d20 = textureLoad(src_mip, clamp(base + vec2<i32>(2, 0), vec2<i32>(0), src_max), 0).r;
        let d21 = textureLoad(src_mip, clamp(base + vec2<i32>(2, 1), vec2<i32>(0), src_max), 0).r;
        m = max(m, max(d20, d21));
    }
    if odd_y {
        let d02 = textureLoad(src_mip, clamp(base + vec2<i32>(0, 2), vec2<i32>(0), src_max), 0).r;
        let d12 = textureLoad(src_mip, clamp(base + vec2<i32>(1, 2), vec2<i32>(0), src_max), 0).r;
        m = max(m, max(d02, d12));
    }
    if odd_x && odd_y {
        let d22 = textureLoad(src_mip, clamp(base + vec2<i32>(2, 2), vec2<i32>(0), src_max), 0).r;
        m = max(m, d22);
    }
    textureStore(dst_mip, vec2<i32>(i32(gid.x), i32(gid.y)), vec4<f32>(m, 0.0, 0.0, 0.0));
}
"#;

const MESHLET_RASTER_WGSL: &str = r#"
struct RasterUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    weather_wind: vec4<f32>, // x = time_s, y = wetness, z = snow_coverage, w = wind_strength
};

struct MeshletInstanceGpu {
    model0: vec4<f32>,
    model1: vec4<f32>,
    model2: vec4<f32>,
    model3: vec4<f32>,
    albedo_metallic: vec4<f32>,
    roughness_scale: vec4<f32>, // x = roughness, y = scale, z = lod_bias, w = foliage_wind_weight
};

@group(0) @binding(0) var<uniform> u: RasterUniforms;
@group(0) @binding(1) var<storage, read> instances: array<MeshletInstanceGpu>;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) inst_idx: u32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) albedo_metallic: vec4<f32>,
    @location(3) roughness: f32,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    let inst_idx = in.inst_idx;
    let inst = instances[inst_idx];
    let model = mat4x4<f32>(inst.model0, inst.model1, inst.model2, inst.model3);
    var pos = in.position;
    let foliage_w = inst.roughness_scale.w;
    if foliage_w > 0.001 && u.weather_wind.w > 0.001 {
        let sway = sin(u.weather_wind.x * 2.6 + pos.x * 3.1 + pos.z * 2.3 + f32(inst_idx) * 0.7)
            * 0.06 * foliage_w * u.weather_wind.w * max(pos.y, 0.0);
        pos.x += sway;
        pos.z += sway * 0.5;
    }
    let world = model * vec4<f32>(pos, 1.0);
    var out: VsOut;
    out.clip = u.view_proj * world;
    out.world_pos = world.xyz;
    out.normal = normalize((model * vec4<f32>(in.normal, 0.0)).xyz);
    out.albedo_metallic = inst.albedo_metallic;
    out.roughness = max(inst.roughness_scale.x, 0.04);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let v = normalize(u.camera_pos.xyz - in.world_pos);
    let l = normalize(u.light_dir.xyz);
    let h = normalize(v + l);
    let nov = max(dot(n, v), 1.0e-4);
    let nol = max(dot(n, l), 0.0);
    let noh = max(dot(n, h), 0.0);
    let voh = max(dot(v, h), 0.0);

    var albedo = in.albedo_metallic.rgb;
    let metallic = clamp(in.albedo_metallic.w, 0.0, 1.0);
    var roughness = in.roughness;

    // Weather wetness & upward snow accumulation.
    let wetness = clamp(u.weather_wind.y, 0.0, 1.0);
    if wetness > 0.01 {
        albedo *= mix(1.0, 0.55, wetness * (1.0 - metallic));
        roughness = mix(roughness, 0.08, wetness * 0.8);
    }
    let snow = clamp(u.weather_wind.z, 0.0, 1.0);
    if snow > 0.01 {
        let snow_mask = smoothstep(0.55, 0.85, n.y) * snow;
        albedo = mix(albedo, vec3<f32>(0.90, 0.93, 0.97), snow_mask);
        roughness = mix(roughness, 0.52, snow_mask);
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

    let direct = (diff + spec) * u.light_color.rgb * u.light_dir.w * nol;
    let hemi = mix(vec3<f32>(0.12, 0.10, 0.09), vec3<f32>(0.36, 0.52, 0.82), n.y * 0.5 + 0.5);
    var hdr = direct + albedo * (1.0 - metallic * 0.85) * hemi * 0.45;
    let dist = length(u.camera_pos.xyz - in.world_pos);
    let fog_f = clamp(1.0 - exp(-max(dist - 12.0, 0.0) * 0.0085), 0.0, 0.78);
    hdr = mix(hdr, vec3<f32>(0.42, 0.56, 0.76), fog_f);
    let mapped = clamp((hdr * (2.51 * hdr + 0.03)) / (hdr * (2.43 * hdr + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(mapped, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct MeshletGpu {
    /// xyz = local bounding sphere center, w = radius.
    pub sphere: [f32; 4],
    /// xyz = parent enclosing sphere center, w = parent radius.
    pub parent_sphere: [f32; 4],
    /// xyz = unit normal cone axis, w = sin(half_angle) backface cutoff (>= 1.0 disables).
    pub cone: [f32; 4],
    /// x = self_error, y = parent_error (>= 1e20 at root), z = lod_level, w = reserved.
    pub error_lod: [f32; 4],
    /// x = first_index, y = index_count, z = base_vertex, w = triangle_count.
    pub draw_info: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct MeshletInstanceGpu {
    pub model: [[f32; 4]; 4],
    pub albedo_metallic: [f32; 4],
    /// x = roughness, y = uniform_scale, z = lod_bias, w = foliage_wind_weight
    pub roughness_scale: [f32; 4],
}

impl MeshletInstanceGpu {
    pub fn from_instance(inst: &MeshInstance, lod_bias: f32, foliage_wind_weight: f32) -> Self {
        let model = Mat4::from_translation(Vec3::from_array(inst.position))
            * Mat4::from_rotation_y(inst.yaw)
            * Mat4::from_scale(Vec3::splat(inst.scale));
        Self {
            model: model.to_cols_array_2d(),
            albedo_metallic: [inst.albedo[0], inst.albedo[1], inst.albedo[2], inst.metallic],
            roughness_scale: [inst.roughness, inst.scale, lod_bias, foliage_wind_weight],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MeshletCullStats {
    pub visible_meshlets: u32,
    pub visible_triangles: u32,
    pub frustum_culled: u32,
    pub cone_culled: u32,
    pub lod_culled: u32,
    pub total_tested: u32,
    pub lod0_drawn: u32,
    pub lod_coarse_drawn: u32,
    pub occlusion_culled: u32,
    pub _pad: [u32; 3],
}

impl MeshletCullStats {
    /// Clusters surviving Pass-1 cull (drawn before Pass-1 Hi-Z build).
    #[inline]
    pub fn pass1_visible(&self) -> u32 {
        self._pad[0]
    }

    /// Clusters recovered in Pass-2 disocclusion re-test (drawn in Pass 2).
    #[inline]
    pub fn pass2_visible(&self) -> u32 {
        self._pad[1]
    }

    /// Clusters rejected by Pass-1 prior-frame Hi-Z and queued into `occluded_list` for Pass 2.
    #[inline]
    pub fn pass1_occluded(&self) -> u32 {
        self._pad[2]
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct CullUniformsGpu {
    pub view_proj: [[f32; 4]; 4],
    pub prev_view_proj: [[f32; 4]; 4],
    pub frustum_planes: [[f32; 4]; 6],
    pub camera_pos_fov_scale: [f32; 4],
    pub params: [f32; 4],
    pub hiz_params: [f32; 4],
    pub counts: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RasterUniformsGpu {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light_dir: [f32; 4],
    light_color: [f32; 4],
    weather_wind: [f32; 4],
}

/// Complete hierarchical Meshlet DAG ready for GPU upload.
#[derive(Clone, Debug)]
pub struct MeshletDag {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub meshlets: Vec<MeshletGpu>,
    pub lod_levels: u32,
    pub lod0_triangles: u32,
    pub lod0_meshlets: u32,
}

fn compute_sphere(points: &[Vec3]) -> (Vec3, f32) {
    if points.is_empty() {
        return (Vec3::ZERO, 0.0);
    }
    let mut min_p = Vec3::splat(f32::INFINITY);
    let mut max_p = Vec3::splat(f32::NEG_INFINITY);
    for &p in points {
        min_p = min_p.min(p);
        max_p = max_p.max(p);
    }
    let center = (min_p + max_p) * 0.5;
    let mut r_sq = 0.0f32;
    for &p in points {
        r_sq = r_sq.max((p - center).length_squared());
    }
    (center, r_sq.sqrt().max(1.0e-5))
}

fn merge_spheres(a_c: Vec3, a_r: f32, b_c: Vec3, b_r: f32) -> (Vec3, f32) {
    let diff = b_c - a_c;
    let dist = diff.length();
    if a_r >= dist + b_r {
        return (a_c, a_r);
    }
    if b_r >= dist + a_r {
        return (b_c, b_r);
    }
    let new_r = (dist + a_r + b_r) * 0.5;
    let new_c = if dist > 1.0e-6 {
        a_c + diff * ((new_r - a_r) / dist)
    } else {
        a_c
    };
    (new_c, new_r)
}

fn compute_normal_cone(tri_normals: &[Vec3]) -> [f32; 4] {
    if tri_normals.is_empty() {
        return [0.0, 1.0, 0.0, 1.0];
    }
    let mut avg = Vec3::ZERO;
    for &n in tri_normals {
        avg += n;
    }
    let len = avg.length();
    if len < 1.0e-4 {
        return [0.0, 1.0, 0.0, 1.0];
    }
    let axis = avg / len;
    let mut min_dot = 1.0f32;
    for &n in tri_normals {
        min_dot = min_dot.min(axis.dot(n));
    }
    if min_dot <= 0.1 {
        // Hemisphere or wider spread: disable cone culling safely.
        return [axis.x, axis.y, axis.z, 1.0];
    }
    // Backface cutoff: sin(half_angle) = sqrt(1 - min_dot^2).
    let sin_half = (1.0 - min_dot * min_dot).max(0.0).sqrt();
    [axis.x, axis.y, axis.z, sin_half.clamp(0.0, 0.98)]
}

pub(crate) trait MeshletVert: Copy {
    fn pos(&self) -> Vec3;
    fn norm(&self) -> Vec3;
    fn with_pos_norm(&self, pos: Vec3, norm: Vec3) -> Self;
    fn lerp_vert(&self, other: &Self, t: f32, pos: Vec3) -> Self;
}

impl MeshletVert for Vertex {
    #[inline]
    fn pos(&self) -> Vec3 {
        Vec3::from_array(self.position)
    }
    #[inline]
    fn norm(&self) -> Vec3 {
        Vec3::from_array(self.normal)
    }
    #[inline]
    fn with_pos_norm(&self, pos: Vec3, norm: Vec3) -> Self {
        Self {
            position: pos.to_array(),
            normal: norm.try_normalize().unwrap_or(Vec3::Y).to_array(),
        }
    }
    #[inline]
    fn lerp_vert(&self, other: &Self, t: f32, pos: Vec3) -> Self {
        let n = (self.norm() * (1.0 - t) + other.norm() * t)
            .try_normalize()
            .unwrap_or(Vec3::Y);
        Self {
            position: pos.to_array(),
            normal: n.to_array(),
        }
    }
}

impl MeshletVert for DrawVertex {
    #[inline]
    fn pos(&self) -> Vec3 {
        Vec3::from_array(self.vertex.position)
    }
    #[inline]
    fn norm(&self) -> Vec3 {
        Vec3::from_array(self.vertex.normal)
    }
    #[inline]
    fn with_pos_norm(&self, pos: Vec3, norm: Vec3) -> Self {
        Self {
            vertex: Vertex {
                position: pos.to_array(),
                normal: norm.try_normalize().unwrap_or(Vec3::Y).to_array(),
            },
            uv: self.uv,
            tangent: self.tangent,
        }
    }
    #[inline]
    fn lerp_vert(&self, other: &Self, t: f32, pos: Vec3) -> Self {
        let n = (self.norm() * (1.0 - t) + other.norm() * t)
            .try_normalize()
            .unwrap_or(Vec3::Y);
        let uv = [
            self.uv[0] * (1.0 - t) + other.uv[0] * t,
            self.uv[1] * (1.0 - t) + other.uv[1] * t,
        ];
        let t_xyz = Vec3::new(
            self.tangent[0] * (1.0 - t) + other.tangent[0] * t,
            self.tangent[1] * (1.0 - t) + other.tangent[1] * t,
            self.tangent[2] * (1.0 - t) + other.tangent[2] * t,
        )
        .try_normalize()
        .unwrap_or(Vec3::new(self.tangent[0], self.tangent[1], self.tangent[2]));
        Self {
            vertex: Vertex {
                position: pos.to_array(),
                normal: n.to_array(),
            },
            uv,
            tangent: [t_xyz.x, t_xyz.y, t_xyz.z, self.tangent[3]],
        }
    }
}

/// Partition an indexed mesh into hardware-aligned spatial meshlets (<=64 verts, <=124 tris).
#[allow(clippy::too_many_arguments)]
fn build_level_meshlets<V: MeshletVert>(
    vertices: &[V],
    indices: &[u32],
    lod_level: u32,
    self_error: f32,
    owner_inst: f32,
    double_sided: bool,
    out_vertices: &mut Vec<V>,
    out_indices: &mut Vec<u32>,
) -> Vec<MeshletGpu> {
    let tri_count = indices.len() / 3;
    if tri_count == 0 {
        return Vec::new();
    }

    // Spatial Morton-like sort of triangles by quantized centroid so clusters are spatially tight.
    let mut min_p = Vec3::splat(f32::INFINITY);
    let mut max_p = Vec3::splat(f32::NEG_INFINITY);
    for v in vertices {
        let p = v.pos();
        min_p = min_p.min(p);
        max_p = max_p.max(p);
    }
    let inv_ext = Vec3::ONE / (max_p - min_p).max(Vec3::splat(1.0e-4));

    let expand_bits = |mut v: u32| -> u32 {
        v = (v | (v << 16)) & 0x0300_00FF;
        v = (v | (v << 8)) & 0x0300_F00F;
        v = (v | (v << 4)) & 0x030C_30C3;
        v = (v | (v << 2)) & 0x0924_9249;
        v
    };

    let mut tri_order: Vec<(u32, usize)> = Vec::with_capacity(tri_count);
    for t in 0..tri_count {
        let i0 = indices[t * 3] as usize;
        let i1 = indices[t * 3 + 1] as usize;
        let i2 = indices[t * 3 + 2] as usize;
        let c = (vertices[i0].pos() + vertices[i1].pos() + vertices[i2].pos()) * (1.0 / 3.0);
        let q = ((c - min_p) * inv_ext).clamp(Vec3::ZERO, Vec3::ONE) * 1023.0;
        let code = expand_bits(q.x as u32)
            | (expand_bits(q.y as u32) << 1)
            | (expand_bits(q.z as u32) << 2);
        tri_order.push((code, t));
    }
    tri_order.sort_unstable_by_key(|&(code, _)| code);

    let mut meshlets = Vec::new();
    let mut local_map: HashMap<u32, u32> = HashMap::with_capacity(MAX_MESHLET_VERTICES);
    let mut cluster_verts: Vec<V> = Vec::with_capacity(MAX_MESHLET_VERTICES);
    let mut cluster_tris: Vec<[u32; 3]> = Vec::with_capacity(MAX_MESHLET_TRIANGLES);
    let mut cluster_normals: Vec<Vec3> = Vec::with_capacity(MAX_MESHLET_TRIANGLES);

    let flush = |meshlets: &mut Vec<MeshletGpu>,
                 out_vertices: &mut Vec<V>,
                 out_indices: &mut Vec<u32>,
                 cluster_verts: &mut Vec<V>,
                 cluster_tris: &mut Vec<[u32; 3]>,
                 cluster_normals: &mut Vec<Vec3>,
                 local_map: &mut HashMap<u32, u32>| {
        if cluster_tris.is_empty() {
            return;
        }
        let base_vertex = out_vertices.len() as u32;
        let first_index = out_indices.len() as u32;
        let pts: Vec<Vec3> = cluster_verts.iter().map(|v| v.pos()).collect();
        let (center, radius) = compute_sphere(&pts);
        let mut cone = compute_normal_cone(cluster_normals);
        if double_sided {
            cone[3] = 1.0;
        }

        out_vertices.extend_from_slice(cluster_verts);
        for tri in cluster_tris.iter() {
            out_indices.extend_from_slice(tri);
        }
        let tri_cnt = cluster_tris.len() as u32;
        meshlets.push(MeshletGpu {
            sphere: [center.x, center.y, center.z, radius],
            parent_sphere: [center.x, center.y, center.z, radius],
            cone,
            error_lod: [self_error, 1.0e20, lod_level as f32, owner_inst],
            draw_info: [first_index, tri_cnt * 3, base_vertex, tri_cnt],
        });

        cluster_verts.clear();
        cluster_tris.clear();
        cluster_normals.clear();
        local_map.clear();
    };

    for &(_, t) in &tri_order {
        let g = [indices[t * 3], indices[t * 3 + 1], indices[t * 3 + 2]];
        let new_verts = g.iter().filter(|id| !local_map.contains_key(id)).count();
        if cluster_tris.len() >= MAX_MESHLET_TRIANGLES
            || cluster_verts.len() + new_verts > MAX_MESHLET_VERTICES
        {
            flush(
                &mut meshlets,
                out_vertices,
                out_indices,
                &mut cluster_verts,
                &mut cluster_tris,
                &mut cluster_normals,
                &mut local_map,
            );
        }
        let mut local_tri = [0u32; 3];
        for k in 0..3 {
            let gid = g[k];
            let lid = *local_map.entry(gid).or_insert_with(|| {
                let id = cluster_verts.len() as u32;
                cluster_verts.push(vertices[gid as usize]);
                id
            });
            local_tri[k] = lid;
        }
        let p0 = cluster_verts[local_tri[0] as usize].pos();
        let p1 = cluster_verts[local_tri[1] as usize].pos();
        let p2 = cluster_verts[local_tri[2] as usize].pos();
        let fn_vec = (p1 - p0).cross(p2 - p0);
        if fn_vec.length_squared() > 1.0e-12 {
            cluster_normals.push(fn_vec.normalize());
        }
        cluster_tris.push(local_tri);
    }

    flush(
        &mut meshlets,
        out_vertices,
        out_indices,
        &mut cluster_verts,
        &mut cluster_tris,
        &mut cluster_normals,
        &mut local_map,
    );

    meshlets
}

/// Garland-Heckbert symmetric 4x4 Quadric Error Metric matrix.
#[derive(Clone, Copy, Default)]
struct Quadric {
    a00: f64, a01: f64, a02: f64, a03: f64,
    a11: f64, a12: f64, a13: f64,
    a22: f64, a23: f64,
    a33: f64,
}

impl Quadric {
    #[inline]
    fn add_plane(&mut self, a: f64, b: f64, c: f64, d: f64, weight: f64) {
        self.a00 += weight * a * a;
        self.a01 += weight * a * b;
        self.a02 += weight * a * c;
        self.a03 += weight * a * d;
        self.a11 += weight * b * b;
        self.a12 += weight * b * c;
        self.a13 += weight * b * d;
        self.a22 += weight * c * c;
        self.a23 += weight * c * d;
        self.a33 += weight * d * d;
    }

    #[inline]
    fn add(&self, o: &Self) -> Self {
        Self {
            a00: self.a00 + o.a00,
            a01: self.a01 + o.a01,
            a02: self.a02 + o.a02,
            a03: self.a03 + o.a03,
            a11: self.a11 + o.a11,
            a12: self.a12 + o.a12,
            a13: self.a13 + o.a13,
            a22: self.a22 + o.a22,
            a23: self.a23 + o.a23,
            a33: self.a33 + o.a33,
        }
    }

    #[inline]
    fn eval(&self, p: Vec3) -> f64 {
        let (x, y, z) = (p.x as f64, p.y as f64, p.z as f64);
        (self.a00 * x * x
            + 2.0 * self.a01 * x * y
            + 2.0 * self.a02 * x * z
            + 2.0 * self.a03 * x
            + self.a11 * y * y
            + 2.0 * self.a12 * y * z
            + 2.0 * self.a13 * y
            + self.a22 * z * z
            + 2.0 * self.a23 * z
            + self.a33)
            .max(0.0)
    }

    /// Solve optimal 3D point minimizing v^T Q v, falling back cleanly if ill-conditioned.
    fn optimal_point(&self, p_u: Vec3, p_v: Vec3) -> (Vec3, f64, f32) {
        let mid = (p_u + p_v) * 0.5;
        let eu = self.eval(p_u);
        let ev = self.eval(p_v);
        let em = self.eval(mid);
        let (best_p, best_e, best_t) = if em <= eu && em <= ev {
            (mid, em, 0.5)
        } else if eu <= ev {
            (p_u, eu, 0.0)
        } else {
            (p_v, ev, 1.0)
        };

        let det = self.a00 * (self.a11 * self.a22 - self.a12 * self.a12)
            - self.a01 * (self.a01 * self.a22 - self.a12 * self.a02)
            + self.a02 * (self.a01 * self.a12 - self.a11 * self.a02);
        let trace = (self.a00.abs() + self.a11.abs() + self.a22.abs()).max(1.0e-6);
        let edge_len = (p_v - p_u).length().max(1.0e-5);
        if det.abs() > 1.0e-4 * (trace * trace * trace) {
            let inv_det = 1.0 / det;
            let bx = -self.a03;
            let by = -self.a13;
            let bz = -self.a23;
            let dx = bx * (self.a11 * self.a22 - self.a12 * self.a12)
                - self.a01 * (by * self.a22 - self.a12 * bz)
                + self.a02 * (by * self.a12 - self.a11 * bz);
            let dy = self.a00 * (by * self.a22 - self.a12 * bz)
                - bx * (self.a01 * self.a22 - self.a12 * self.a02)
                + self.a02 * (self.a01 * bz - by * self.a02);
            let dz = self.a00 * (self.a11 * bz - by * self.a12)
                - self.a01 * (self.a01 * bz - by * self.a02)
                + bx * (self.a01 * self.a12 - self.a11 * self.a02);
            let cand = Vec3::new((dx * inv_det) as f32, (dy * inv_det) as f32, (dz * inv_det) as f32);
            if cand.is_finite() && (cand - mid).length() <= edge_len * 0.52 {
                let ec = self.eval(cand);
                if ec <= best_e + 1.0e-10 {
                    let d_uv = p_v - p_u;
                    let t = ((cand - p_u).dot(d_uv) / d_uv.length_squared().max(1.0e-10)).clamp(0.0, 1.0);
                    return (cand, ec, t);
                }
            }
        }
        (best_p, best_e, best_t)
    }
}

#[derive(Clone, Copy)]
struct CollapseCand {
    cost: f64,
    u: u32,
    v: u32,
    ver_u: u32,
    ver_v: u32,
    pos: Vec3,
    t: f32,
}

impl PartialEq for CollapseCand {
    fn eq(&self, other: &Self) -> bool {
        self.cost == other.cost && self.u == other.u && self.v == other.v
    }
}
impl Eq for CollapseCand {}
impl PartialOrd for CollapseCand {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for CollapseCand {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap by cost.
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| self.u.cmp(&other.u))
            .then_with(|| self.v.cmp(&other.v))
    }
}

/// Boundary-Locked Quadric Error Metrics (QEM) cluster decimator.
/// Locks open-mesh and UV-seam boundary vertices to prevent LOD seam cracks while minimizing
/// surface deviation via Garland-Heckbert quadrics.
fn decimate_for_dag_level<V: MeshletVert>(
    vertices: &[V],
    indices: &[u32],
    ratio: f32,
) -> (Vec<V>, Vec<u32>, f32) {
    let n_verts = vertices.len();
    let n_tris = indices.len() / 3;
    if n_verts < 8 || n_tris < 12 {
        return (vertices.to_vec(), indices.to_vec(), 0.0);
    }

    // 1. Detect boundary edges (incident triangle count == 1) and accumulate vertex quadrics.
    let mut edge_counts: HashMap<(u32, u32), u32> = HashMap::with_capacity(n_tris * 3 / 2);
    let mut quadrics = vec![Quadric::default(); n_verts];
    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(n_tris);
    let mut v_tris: Vec<Vec<u32>> = vec![Vec::new(); n_verts];

    for (ti, tri) in indices.as_chunks::<3>().0.iter().enumerate() {
        let (i0, i1, i2) = (tri[0], tri[1], tri[2]);
        if i0 == i1 || i1 == i2 || i2 == i0 {
            continue;
        }
        let p0 = vertices[i0 as usize].pos();
        let p1 = vertices[i1 as usize].pos();
        let p2 = vertices[i2 as usize].pos();
        let cross = (p1 - p0).cross(p2 - p0);
        let area2 = cross.length();
        if area2 > 1.0e-10 {
            let n = cross / area2;
            let d = -n.dot(p0) as f64;
            let w = (area2 as f64).max(1.0e-6);
            quadrics[i0 as usize].add_plane(n.x as f64, n.y as f64, n.z as f64, d, w);
            quadrics[i1 as usize].add_plane(n.x as f64, n.y as f64, n.z as f64, d, w);
            quadrics[i2 as usize].add_plane(n.x as f64, n.y as f64, n.z as f64, d, w);
        }
        let tid = tris.len() as u32;
        tris.push([i0, i1, i2]);
        if n_tris <= 60_000 {
            v_tris[i0 as usize].push(tid);
            v_tris[i1 as usize].push(tid);
            v_tris[i2 as usize].push(tid);
        }
        for &(a, b) in &[(i0, i1), (i1, i2), (i2, i0)] {
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_counts.entry(key).or_insert(0) += 1;
        }
        let _ = ti;
    }

    let mut is_boundary = vec![false; n_verts];
    for (&(a, b), &cnt) in &edge_counts {
        if cnt == 1 {
            is_boundary[a as usize] = true;
            is_boundary[b as usize] = true;
        }
    }

    // Fast path for massive single meshes (>60k tris): boundary-locked QEM spatial clustering.
    if tris.len() > 60_000 {
        let mut min_p = Vec3::splat(f32::INFINITY);
        let mut max_p = Vec3::splat(f32::NEG_INFINITY);
        for v in vertices {
            let p = v.pos();
            min_p = min_p.min(p);
            max_p = max_p.max(p);
        }
        let extent = (max_p - min_p).max(Vec3::splat(1.0e-4));
        let max_dim = extent.x.max(extent.y).max(extent.z);
        let target_verts = ((n_verts as f32) * ratio).max(8.0);
        let grid_res = target_verts.cbrt().mul_add(1.8, 2.0).clamp(3.0, 256.0);
        let cell_size = (max_dim / grid_res).max(1.0e-5);

        struct CellAcc<V> {
            idx: u32,
            q: Quadric,
            p_sum: Vec3,
            n_sum: Vec3,
            cnt: u32,
            sample: V,
        }
        let mut cells: HashMap<(i32, i32, i32), CellAcc<V>> = HashMap::new();
        let mut remap = vec![0u32; n_verts];
        let mut out_v: Vec<V> = Vec::with_capacity(n_verts / 2);

        for (i, v) in vertices.iter().enumerate() {
            if is_boundary[i] {
                let idx = out_v.len() as u32;
                out_v.push(*v);
                remap[i] = idx;
                continue;
            }
            let p = v.pos();
            let key = (
                ((p.x - min_p.x) / cell_size).floor() as i32,
                ((p.y - min_p.y) / cell_size).floor() as i32,
                ((p.z - min_p.z) / cell_size).floor() as i32,
            );
            let entry = cells.entry(key).or_insert_with(|| {
                let idx = out_v.len() as u32;
                out_v.push(*v);
                CellAcc {
                    idx,
                    q: Quadric::default(),
                    p_sum: Vec3::ZERO,
                    n_sum: Vec3::ZERO,
                    cnt: 0,
                    sample: *v,
                }
            });
            entry.q = entry.q.add(&quadrics[i]);
            entry.p_sum += p;
            entry.n_sum += v.norm();
            entry.cnt += 1;
            remap[i] = entry.idx;
        }
        for acc in cells.values() {
            let avg_p = acc.p_sum / acc.cnt.max(1) as f32;
            let (opt_p, _, _) = acc.q.optimal_point(avg_p, acc.sample.pos());
            let pos = if (opt_p - avg_p).length() <= cell_size * 0.85 {
                opt_p
            } else {
                avg_p
            };
            out_v[acc.idx as usize] = acc.sample.with_pos_norm(pos, acc.n_sum);
        }
        let mut err_sq_sum = 0.0f64;
        for (i, v) in vertices.iter().enumerate() {
            err_sq_sum += (v.pos() - out_v[remap[i] as usize].pos()).length_squared() as f64;
        }
        let rms_err = ((err_sq_sum / n_verts.max(1) as f64).sqrt() as f32).max(cell_size * 0.25);
        let mut out_i = Vec::with_capacity(indices.len());
        for tri in &tris {
            let a = remap[tri[0] as usize];
            let b = remap[tri[1] as usize];
            let c = remap[tri[2] as usize];
            if a != b && b != c && c != a {
                out_i.extend_from_slice(&[a, b, c]);
            }
        }
        return (out_v, out_i, rms_err);
    }

    // 2. Iterative Boundary-Locked QEM Edge-Collapse (Garland-Heckbert).
    let mut cur_verts = vertices.to_vec();
    let mut parent: Vec<u32> = (0..n_verts as u32).collect();
    let mut version = vec![0u32; n_verts];
    let mut tri_alive = vec![true; tris.len()];
    let mut active_tris = tris.len();
    let target_tris = ((tris.len() as f32) * ratio).max(12.0) as usize;

    let eval_edge = |u: u32,
                     v: u32,
                     cur_verts: &[V],
                     quadrics: &[Quadric],
                     is_boundary: &[bool],
                     version: &[u32]|
     -> Option<CollapseCand> {
        let bu = is_boundary[u as usize];
        let bv = is_boundary[v as usize];
        // Strictly lock boundary-to-boundary edges (zero seam cracks!).
        if bu && bv {
            return None;
        }
        let pu = cur_verts[u as usize].pos();
        let pv = cur_verts[v as usize].pos();
        let q = quadrics[u as usize].add(&quadrics[v as usize]);
        let (pos, cost, t) = if bu {
            // Collapse interior v -> locked boundary u (boundary position stays exact!).
            (pu, q.eval(pu) * 2.5 + 1.0e-7, 0.0)
        } else if bv {
            // Collapse interior u -> locked boundary v (boundary position stays exact!).
            (pv, q.eval(pv) * 2.5 + 1.0e-7, 1.0)
        } else {
            q.optimal_point(pu, pv)
        };
        Some(CollapseCand {
            cost,
            u,
            v,
            ver_u: version[u as usize],
            ver_v: version[v as usize],
            pos,
            t,
        })
    };

    let mut heap = BinaryHeap::with_capacity(edge_counts.len());
    for &(u, v) in edge_counts.keys() {
        if let Some(c) = eval_edge(u, v, &cur_verts, &quadrics, &is_boundary, &version) {
            heap.push(c);
        }
    }

    let find = |mut x: u32, parent: &mut [u32]| -> u32 {
        while parent[x as usize] != x {
            let p = parent[x as usize];
            parent[x as usize] = parent[p as usize];
            x = p;
        }
        x
    };

    while active_tris > target_tris {
        let Some(cand) = heap.pop() else {
            break;
        };
        let ru = find(cand.u, &mut parent);
        let rv = find(cand.v, &mut parent);
        if ru == rv || ru != cand.u || rv != cand.v {
            continue;
        }
        if version[ru as usize] != cand.ver_u || version[rv as usize] != cand.ver_v {
            continue;
        }
        let bu = is_boundary[ru as usize];
        let bv = is_boundary[rv as usize];
        if bu && bv {
            continue;
        }

        // Keep boundary vertex index if one endpoint is on boundary.
        let (keep, dead, new_pos, lerp_t) = if bv && !bu {
            (rv, ru, cand.pos, 1.0 - cand.t)
        } else {
            (ru, rv, cand.pos, cand.t)
        };

        // Check that moving `keep`/`dead` to `new_pos` does not invert any surviving triangle.
        let mut flips = false;
        for &vid in &[keep, dead] {
            for &tid in &v_tris[vid as usize] {
                if !tri_alive[tid as usize] {
                    continue;
                }
                let mut t = tris[tid as usize];
                t[0] = find(t[0], &mut parent);
                t[1] = find(t[1], &mut parent);
                t[2] = find(t[2], &mut parent);
                if (t[0] == keep || t[1] == keep || t[2] == keep)
                    && (t[0] == dead || t[1] == dead || t[2] == dead)
                {
                    continue;
                }
                let old_p0 = cur_verts[t[0] as usize].pos();
                let old_p1 = cur_verts[t[1] as usize].pos();
                let old_p2 = cur_verts[t[2] as usize].pos();
                let old_n = (old_p1 - old_p0).cross(old_p2 - old_p0);
                let new_p0 = if t[0] == keep || t[0] == dead { new_pos } else { old_p0 };
                let new_p1 = if t[1] == keep || t[1] == dead { new_pos } else { old_p1 };
                let new_p2 = if t[2] == keep || t[2] == dead { new_pos } else { old_p2 };
                let new_n = (new_p1 - new_p0).cross(new_p2 - new_p0);
                let old_l2 = old_n.length_squared();
                let new_l2 = new_n.length_squared();
                if old_l2 > 1.0e-12
                    && new_l2 > 1.0e-12
                    && old_n.dot(new_n) <= 0.1 * (old_l2 * new_l2).sqrt()
                {
                    flips = true;
                    break;
                }
            }
            if flips {
                break;
            }
        }
        if flips {
            continue;
        }

        // Commit collapse: dead -> keep.
        parent[dead as usize] = keep;
        if !is_boundary[keep as usize] {
            cur_verts[keep as usize] = cur_verts[keep as usize].lerp_vert(
                &cur_verts[dead as usize],
                lerp_t,
                new_pos,
            );
        }
        quadrics[keep as usize] = quadrics[keep as usize].add(&quadrics[dead as usize]);
        version[keep as usize] = version[keep as usize].wrapping_add(1);
        version[dead as usize] = version[dead as usize].wrapping_add(1);

        let moved_tris = std::mem::take(&mut v_tris[dead as usize]);
        v_tris[keep as usize].extend(moved_tris);

        // Retire degenerate triangles and collect neighboring vertices for priority update.
        let mut neighbors: Vec<u32> = Vec::with_capacity(16);
        let mut kept_list: Vec<u32> = Vec::with_capacity(v_tris[keep as usize].len());
        for &tid in &v_tris[keep as usize] {
            if !tri_alive[tid as usize] {
                continue;
            }
            let mut t = tris[tid as usize];
            t[0] = find(t[0], &mut parent);
            t[1] = find(t[1], &mut parent);
            t[2] = find(t[2], &mut parent);
            tris[tid as usize] = t;
            if t[0] == t[1] || t[1] == t[2] || t[2] == t[0] {
                tri_alive[tid as usize] = false;
                active_tris = active_tris.saturating_sub(1);
                continue;
            }
            kept_list.push(tid);
            for &nv in &t {
                if nv != keep && !neighbors.contains(&nv) {
                    neighbors.push(nv);
                }
            }
        }
        v_tris[keep as usize] = kept_list;

        for nv in neighbors {
            let (a, b) = if keep < nv { (keep, nv) } else { (nv, keep) };
            if let Some(c) = eval_edge(a, b, &cur_verts, &quadrics, &is_boundary, &version) {
                heap.push(c);
            }
        }
    }

    // Compact surviving vertices & triangles and measure exact RMS geometric error.
    let mut compact_map = vec![u32::MAX; n_verts];
    let mut out_v = Vec::with_capacity(n_verts);
    let mut out_i = Vec::with_capacity(active_tris * 3);
    for (tid, tri) in tris.iter().enumerate() {
        if !tri_alive[tid] {
            continue;
        }
        let a = find(tri[0], &mut parent);
        let b = find(tri[1], &mut parent);
        let c = find(tri[2], &mut parent);
        if a == b || b == c || c == a {
            continue;
        }
        let mut mapped = [0u32; 3];
        for (k, &v_idx) in [a, b, c].iter().enumerate() {
            let cid = compact_map[v_idx as usize];
            if cid == u32::MAX {
                let new_id = out_v.len() as u32;
                compact_map[v_idx as usize] = new_id;
                out_v.push(cur_verts[v_idx as usize]);
                mapped[k] = new_id;
            } else {
                mapped[k] = cid;
            }
        }
        out_i.extend_from_slice(&mapped);
    }

    let mut err_sq_sum = 0.0f64;
    let mut max_err_sq = 0.0f64;
    for (i, orig_v) in vertices.iter().enumerate() {
        let rep = find(i as u32, &mut parent);
        let d2 = (orig_v.pos() - cur_verts[rep as usize].pos()).length_squared() as f64;
        err_sq_sum += d2;
        max_err_sq = max_err_sq.max(d2);
    }
    let rms_err = ((err_sq_sum / n_verts.max(1) as f64).sqrt() as f32)
        .max((max_err_sq.sqrt() as f32) * 0.25);

    (out_v, out_i, rms_err)
}

/// Append one mesh's monotonic Cluster LOD DAG into shared vertex/index/meshlet buffers.
#[allow(clippy::too_many_arguments)]
fn append_mesh_dag<V: MeshletVert>(
    vertices: &[V],
    indices: &[u32],
    max_levels: u32,
    owner_inst: f32,
    double_sided: bool,
    all_vertices: &mut Vec<V>,
    all_indices: &mut Vec<u32>,
    all_meshlets: &mut Vec<MeshletGpu>,
) -> (u32, u32, u32) {
    let mut cur_verts = vertices.to_vec();
    let mut cur_indices = indices.to_vec();
    let mut cur_error = 0.0f32;
    let mut prev_level_range: Option<std::ops::Range<usize>> = None;
    let mut lod0_triangles = 0u32;
    let mut lod0_meshlets = 0u32;
    let mut built_levels = 0u32;

    for level in 0..max_levels.clamp(1, 6) {
        let start = all_meshlets.len();
        let level_meshlets = build_level_meshlets(
            &cur_verts,
            &cur_indices,
            level,
            cur_error,
            owner_inst,
            double_sided,
            all_vertices,
            all_indices,
        );
        if level_meshlets.is_empty() {
            break;
        }
        let end = start + level_meshlets.len();
        if level == 0 {
            lod0_meshlets = level_meshlets.len() as u32;
            lod0_triangles = level_meshlets.iter().map(|m| m.draw_info[3]).sum();
        }
        all_meshlets.extend(level_meshlets);
        built_levels = level + 1;

        if let Some(prev_range) = prev_level_range {
            let mut enc_c = Vec3::from_array([
                all_meshlets[prev_range.start].sphere[0],
                all_meshlets[prev_range.start].sphere[1],
                all_meshlets[prev_range.start].sphere[2],
            ]);
            let mut enc_r = all_meshlets[prev_range.start].sphere[3];
            for m in &all_meshlets[prev_range.start + 1..end] {
                let mc = Vec3::new(m.sphere[0], m.sphere[1], m.sphere[2]);
                let (nc, nr) = merge_spheres(enc_c, enc_r, mc, m.sphere[3]);
                enc_c = nc;
                enc_r = nr;
            }
            for m in &mut all_meshlets[prev_range] {
                m.parent_sphere = [enc_c.x, enc_c.y, enc_c.z, enc_r];
                m.error_lod[1] = cur_error;
            }
            for m in &mut all_meshlets[start..end] {
                m.error_lod[1] = 1.0e20;
            }
        }
        prev_level_range = Some(start..end);

        if (end - start) <= 2 || cur_indices.len() / 3 <= 64 {
            break;
        }

        let (next_v, next_i, step_err) = decimate_for_dag_level(&cur_verts, &cur_indices, 0.36);
        if next_i.len() >= cur_indices.len() || next_i.len() < 12 {
            break;
        }
        cur_error += step_err.max(1.0e-3);
        cur_verts = next_v;
        cur_indices = next_i;
    }

    (built_levels, lod0_triangles, lod0_meshlets)
}

/// Build a pop-free, monotonic multi-level Virtualized Meshlet Cluster LOD DAG.
pub fn build_meshlet_dag(vertices: &[Vertex], indices: &[u32], max_levels: u32) -> MeshletDag {
    let mut all_vertices = Vec::new();
    let mut all_indices = Vec::new();
    let mut all_meshlets = Vec::new();
    let (built_levels, lod0_triangles, lod0_meshlets) = append_mesh_dag(
        vertices,
        indices,
        max_levels,
        0.0,
        false,
        &mut all_vertices,
        &mut all_indices,
        &mut all_meshlets,
    );

    MeshletDag {
        vertices: all_vertices,
        indices: all_indices,
        meshlets: all_meshlets,
        lod_levels: built_levels,
        lod0_triangles,
        lod0_meshlets,
    }
}

/// Snapshot mesh identity within a renderer's asset namespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MicroMeshAssetVersion {
    pub mesh: crate::RenderMeshHandle,
    pub generation: u64,
}

impl MicroMeshAssetVersion {
    /// Page numbers are local to an asset version.
    pub fn page(self, page: u32) -> MicroMeshPageId {
        MicroMeshPageId { asset: self, page }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MicroMeshPageId {
    pub asset: MicroMeshAssetVersion,
    pub page: u32,
}

/// Material-independent, asset-local snapshot geometry. Cooking needs no device or renderer.
/// Asset pipelines can prepare this on a worker and hand it to the renderer before snapshot sync.
pub struct PreparedMicroMesh {
    version: MicroMeshAssetVersion,
    pub(crate) vertices: Vec<DrawVertex>,
    pub(crate) indices: Vec<u32>,
    pub(crate) meshlets: Vec<MeshletGpu>,
    pub(crate) lod0_triangles: u32,
}

impl PreparedMicroMesh {
    pub fn cook(mesh: &crate::RenderMeshAsset) -> Option<Self> {
        if mesh.indices.is_empty()
            || !mesh.indices.len().is_multiple_of(3)
            || mesh
                .indices
                .iter()
                .any(|&i| i as usize >= mesh.vertices.len())
        {
            return None;
        }
        let vertices: Vec<_> = mesh
            .vertices
            .iter()
            .enumerate()
            .map(|(i, &vertex)| DrawVertex {
                vertex,
                uv: mesh.texcoords.get(i).copied().unwrap_or_default(),
                tangent: mesh.tangents.get(i).copied().unwrap_or_default(),
            })
            .collect();
        let mut prepared = Self {
            version: MicroMeshAssetVersion {
                mesh: mesh.handle,
                generation: mesh.generation,
            },
            vertices: Vec::new(),
            indices: Vec::new(),
            meshlets: Vec::new(),
            lod0_triangles: 0,
        };
        let (_, triangles, _) = append_mesh_dag(
            &vertices,
            &mesh.indices,
            4,
            0.0,
            false,
            &mut prepared.vertices,
            &mut prepared.indices,
            &mut prepared.meshlets,
        );
        prepared.lod0_triangles = triangles;
        Some(prepared)
    }

    pub fn version(&self) -> MicroMeshAssetVersion {
        self.version
    }

    /// Serialize one fully resident asset for offline cooking. This format uses
    /// little-endian 32-bit words and contains asset-local draw offsets.
    pub fn to_cooked_bytes(&self) -> Vec<u8> {
        let mut bytes = b"AMM1".to_vec();
        bytes.extend_from_slice(&self.version.mesh.0.to_le_bytes());
        bytes.extend_from_slice(&self.version.generation.to_le_bytes());
        for count in [self.vertices.len(), self.indices.len(), self.meshlets.len()] {
            bytes.extend_from_slice(&(count as u64).to_le_bytes());
        }
        for words in [
            cast_slice::<DrawVertex, u32>(&self.vertices),
            &self.indices,
            cast_slice::<MeshletGpu, u32>(&self.meshlets),
        ] {
            if cfg!(target_endian = "little") {
                bytes.extend_from_slice(cast_slice(words));
            } else {
                for word in words {
                    bytes.extend_from_slice(&word.to_le_bytes());
                }
            }
        }
        bytes
    }

    /// Read cooked geometry without running the hierarchy builder. Invalid
    /// payloads and payloads for a different asset version are rejected.
    pub fn from_cooked_bytes(version: MicroMeshAssetVersion, bytes: &[u8]) -> Option<Self> {
        let header = bytes.get(..40)?;
        if &header[..4] != b"AMM1"
            || header[4..8] != version.mesh.0.to_le_bytes()
            || header[8..16] != version.generation.to_le_bytes()
        {
            return None;
        }
        let count = |offset| {
            let n = u64::from_le_bytes(header.get(offset..offset + 8)?.try_into().ok()?);
            let n = u32::try_from(n).ok()?;
            Some(n as usize)
        };
        let index_offset = 40usize.checked_add(count(16)?.checked_mul(size_of::<DrawVertex>())?)?;
        let meshlet_offset = index_offset.checked_add(count(24)?.checked_mul(size_of::<u32>())?)?;
        let end = meshlet_offset.checked_add(count(32)?.checked_mul(size_of::<MeshletGpu>())?)?;
        if bytes.len() != end {
            return None;
        }
        let vertices: Vec<DrawVertex> = decode_cooked_words(&bytes[40..index_offset]);
        if !cast_slice::<DrawVertex, f32>(&vertices)
            .iter()
            .all(|value| value.is_finite())
        {
            return None;
        }
        let indices: Vec<u32> = decode_cooked_words(&bytes[index_offset..meshlet_offset]);
        let meshlets: Vec<MeshletGpu> = decode_cooked_words(&bytes[meshlet_offset..]);
        let mut lod0_triangles = 0u32;
        for cluster in &meshlets {
            let [first, index_count, base, triangles] = cluster.draw_info;
            if !(1..=MAX_MESHLET_TRIANGLES as u32).contains(&triangles)
                || index_count != triangles * 3
                || base > i32::MAX as u32
                || !cluster
                    .sphere
                    .iter()
                    .chain(&cluster.parent_sphere)
                    .chain(&cluster.cone)
                    .chain(&cluster.error_lod)
                    .all(|v| v.is_finite())
            {
                return None;
            }
            let cluster_indices =
                indices.get(first as usize..first.checked_add(index_count)? as usize)?;
            if cluster_indices.iter().any(|&index| {
                index as usize >= MAX_MESHLET_VERTICES
                    || u64::from(base) + u64::from(index) >= vertices.len() as u64
            }) {
                return None;
            }
            if cluster.error_lod[2] == 0.0 {
                lod0_triangles = lod0_triangles.checked_add(triangles)?;
            }
        }
        if lod0_triangles == 0 {
            return None;
        }
        Some(Self {
            version,
            vertices,
            indices,
            meshlets,
            lod0_triangles,
        })
    }
}

fn decode_cooked_words<T: Pod>(bytes: &[u8]) -> Vec<T> {
    if cfg!(target_endian = "little") {
        bytes
            .chunks_exact(size_of::<T>())
            .map(bytemuck::pod_read_unaligned)
            .collect()
    } else {
        let words: Vec<_> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes)
            .collect();
        cast_slice(&words).to_vec()
    }
}

/// Procedural multi-octave micro-displacement along surface normals with smooth normal recomputation.
pub fn displace_mesh_micro(
    vertices: &mut [Vertex],
    indices: &[u32],
    amplitude: f32,
    frequency: f32,
) {
    for v in vertices.iter_mut() {
        let p = Vec3::from_array(v.position) * frequency;
        let n = Vec3::from_array(v.normal).normalize_or_zero();
        let h1 = (p.x * 1.7 + p.y * 2.3).sin() * (p.z * 1.9 - p.x * 1.1).cos();
        let h2 = (p.x * 4.3 - p.z * 3.7).sin() * (p.y * 5.1 + p.z * 2.9).cos() * 0.45;
        let ridge = (1.0 - ((p.x * 2.7 + p.z * 3.1).sin()).abs()) * 0.35;
        let disp = (h1 * 0.5 + h2 + ridge) * amplitude;
        v.position = (Vec3::from_array(v.position) + n * disp).to_array();
    }
    let mut acc = vec![Vec3::ZERO; vertices.len()];
    for tri in indices.as_chunks::<3>().0 {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let a = Vec3::from_array(vertices[i0].position);
        let b = Vec3::from_array(vertices[i1].position);
        let c = Vec3::from_array(vertices[i2].position);
        let fn_v = (b - a).cross(c - a);
        acc[i0] += fn_v;
        acc[i1] += fn_v;
        acc[i2] += fn_v;
    }
    for (v, n) in vertices.iter_mut().zip(acc) {
        v.normal = n.try_normalize().unwrap_or(Vec3::Y).to_array();
    }
}

/// Generate a high-resolution UV-sphere with micro-displacement for millions-of-triangles testing.
pub fn generate_displaced_icosphere(
    lat_segs: u32,
    lon_segs: u32,
    radius: f32,
    disp_amp: f32,
) -> (Vec<Vertex>, Vec<u32>) {
    let lat = lat_segs.max(4);
    let lon = lon_segs.max(6);
    let mut verts = Vec::with_capacity(((lat + 1) * (lon + 1)) as usize);
    let mut indices = Vec::with_capacity((lat * lon * 6) as usize);
    for y in 0..=lat {
        let v = y as f32 / lat as f32;
        let theta = v * std::f32::consts::PI;
        let (st, ct) = theta.sin_cos();
        for x in 0..=lon {
            let u = x as f32 / lon as f32;
            let phi = u * std::f32::consts::TAU;
            let (sp, cp) = phi.sin_cos();
            let n = [st * cp, ct, st * sp];
            verts.push(Vertex {
                position: [n[0] * radius, n[1] * radius, n[2] * radius],
                normal: n,
            });
        }
    }
    let stride = lon + 1;
    for y in 0..lat {
        for x in 0..lon {
            let i = y * stride + x;
            indices.extend_from_slice(&[i, i + 1, i + stride, i + 1, i + stride + 1, i + stride]);
        }
    }
    if disp_amp > 0.0 {
        displace_mesh_micro(&mut verts, &indices, disp_amp, 4.5 / radius.max(0.1));
    }
    (verts, indices)
}

pub(crate) fn extract_frustum_planes(vp: Mat4) -> [[f32; 4]; 6] {
    let r0 = vp.row(0);
    let r1 = vp.row(1);
    let r2 = vp.row(2);
    let r3 = vp.row(3);
    let raw = [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2];
    let mut out = [[0.0f32; 4]; 6];
    for (i, p) in raw.iter().enumerate() {
        let len = Vec3::new(p.x, p.y, p.z).length().max(1.0e-6);
        out[i] = [p.x / len, p.y / len, p.z / len, p.w / len];
    }
    out
}

/// GPU Hierarchical-Z (Hi-Z) conservative max-depth mip pyramid for occlusion culling.
pub(crate) struct HizPyramid {
    copy_pipe: wgpu::ComputePipeline,
    copy_bgl: wgpu::BindGroupLayout,
    down_pipe: wgpu::ComputePipeline,
    _tex: wgpu::Texture,
    pub full_view: wgpu::TextureView,
    mip_views: Vec<wgpu::TextureView>,
    down_bgs: Vec<wgpu::BindGroup>,
    pub width: u32,
    pub height: u32,
    pub mip_count: u32,
}

impl HizPyramid {
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let max_dim = w.max(h);
        let mip_count = (32 - max_dim.leading_zeros()).clamp(1, 11);

        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-hiz-pyramid"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: mip_count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        let full_view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let mip_views: Vec<wgpu::TextureView> = (0..mip_count)
            .map(|level| {
                tex.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("aether-hiz-mip"),
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();

        let copy_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-hiz-copy-wgsl"),
            source: wgpu::ShaderSource::Wgsl(HIZ_COPY_WGSL.into()),
        });
        let copy_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-hiz-copy-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::R32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let copy_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-hiz-copy-pl"),
            bind_group_layouts: &[Some(&copy_bgl)],
            immediate_size: 0,
        });
        let copy_pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-hiz-copy-pipe"),
            layout: Some(&copy_pl),
            module: &copy_shader,
            entry_point: Some("cs_hiz_copy"),
            compilation_options: Default::default(),
            cache: None,
        });

        let down_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-hiz-down-wgsl"),
            source: wgpu::ShaderSource::Wgsl(HIZ_DOWNSAMPLE_WGSL.into()),
        });
        let down_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-hiz-down-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::R32Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let down_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-hiz-down-pl"),
            bind_group_layouts: &[Some(&down_bgl)],
            immediate_size: 0,
        });
        let down_pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-hiz-down-pipe"),
            layout: Some(&down_pl),
            module: &down_shader,
            entry_point: Some("cs_hiz_downsample"),
            compilation_options: Default::default(),
            cache: None,
        });

        let mut down_bgs = Vec::with_capacity(mip_count.saturating_sub(1) as usize);
        for level in 1..mip_count as usize {
            down_bgs.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-hiz-down-bg"),
                layout: &down_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&mip_views[level - 1]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&mip_views[level]),
                    },
                ],
            }));
        }

        Self {
            copy_pipe,
            copy_bgl,
            down_pipe,
            _tex: tex,
            full_view,
            mip_views,
            down_bgs,
            width: w,
            height: h,
            mip_count,
        }
    }

    pub fn make_copy_bg(&self, device: &wgpu::Device, depth_view: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-hiz-copy-bg"),
            layout: &self.copy_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.mip_views[0]),
                },
            ],
        })
    }

    pub fn build(&self, encoder: &mut wgpu::CommandEncoder, copy_bg: &wgpu::BindGroup) {
        let mut mw = self.width;
        let mut mh = self.height;
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-hiz-copy"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.copy_pipe);
            cpass.set_bind_group(0, copy_bg, &[]);
            cpass.dispatch_workgroups(mw.div_ceil(8), mh.div_ceil(8), 1);
        }
        for bg in &self.down_bgs {
            mw = (mw / 2).max(1);
            mh = (mh / 2).max(1);
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-hiz-down"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.down_pipe);
            cpass.set_bind_group(0, bg, &[]);
            cpass.dispatch_workgroups(mw.div_ceil(8), mh.div_ceil(8), 1);
        }
    }
}

pub(crate) fn create_cull_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("aether-meshlet-cull-bgl"),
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
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 8,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    })
}

pub(crate) fn create_prep_pass2_pipeline(
    device: &wgpu::Device,
    stats_buf: &wgpu::Buffer,
    pass2_dispatch_buf: &wgpu::Buffer,
    occluded_list_buf: &wgpu::Buffer,
) -> (wgpu::ComputePipeline, wgpu::BindGroup) {
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("aether-meshlet-prep-p2-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-meshlet-prep-p2-bg"),
        layout: &bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: stats_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: pass2_dispatch_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: occluded_list_buf.as_entire_binding() },
        ],
    });
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("aether-meshlet-prep-p2-wgsl"),
        source: wgpu::ShaderSource::Wgsl(CS_PREPARE_PASS2_WGSL.into()),
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("aether-meshlet-prep-p2-pl"),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    let pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
        label: Some("aether-meshlet-prep-p2-pipe"),
        layout: Some(&pl),
        module: &shader,
        entry_point: Some("cs_prepare_pass2"),
        compilation_options: Default::default(),
        cache: None,
    });
    (pipe, bg)
}

/// Real GPU Compute Culling (2-Pass Hi-Z + DAG LOD + Frustum + Cone) + Indirect Draw Meshlet Engine.
pub struct MeshletGpuEngine {
    cull_pass1_pipeline: wgpu::ComputePipeline,
    cull_pass2_pipeline: wgpu::ComputePipeline,
    prep_pass2_pipeline: wgpu::ComputePipeline,
    prep_pass2_bg: wgpu::BindGroup,
    raster_pipeline: wgpu::RenderPipeline,
    cull_bind_group: wgpu::BindGroup,
    raster_bind_group: wgpu::BindGroup,
    cull_uniform_buf: wgpu::Buffer,
    raster_uniform_buf: wgpu::Buffer,
    vertex_buf: wgpu::Buffer,
    index_buf: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
    visible_instances_buf: wgpu::Buffer,
    indirect_buf: wgpu::Buffer,
    _occluded_list_buf: wgpu::Buffer,
    pass2_dispatch_buf: wgpu::Buffer,
    stats_buf: wgpu::Buffer,
    stats_readback_buf: wgpu::Buffer,
    color_tex: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    hiz: HizPyramid,
    hiz_copy_bg: wgpu::BindGroup,
    prev_vp: Cell<Option<Mat4>>,
    meshlet_count: u32,
    instance_count: u32,
    max_draws: u32,
    lod0_triangles_per_instance: u32,
    width: u32,
    height: u32,
}

impl MeshletGpuEngine {
    pub fn new(
        device: &wgpu::Device,
        dag: &MeshletDag,
        instances: &[MeshletInstanceGpu],
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        if dag.meshlets.is_empty() || instances.is_empty() {
            return Err(RenderError::Geometry("meshlet DAG and instances must be non-empty"));
        }
        let meshlet_count = dag.meshlets.len() as u32;
        let instance_count = instances.len() as u32;
        // Max visible meshlets per frame (a continuous DAG cut renders <= lod0_meshlets per instance).
        let max_draws = (dag.lod0_meshlets.max(1) * instance_count).min(262_144);
        let occluded_cap = u64::from(meshlet_count)
            .saturating_mul(u64::from(instance_count))
            .clamp(1, 1_048_576);

        let vertex_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-meshlet-vb"),
            contents: cast_slice(&dag.vertices),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
        });
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-meshlet-ib"),
            contents: cast_slice(&dag.indices),
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::STORAGE,
        });
        let meshlet_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-meshlet-ssbo"),
            contents: cast_slice(&dag.meshlets),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let instance_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-meshlet-inst-ssbo"),
            contents: cast_slice(instances),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        // Disjoint Pass-1 [0..max_draws) and Pass-2 [max_draws..2*max_draws) slices.
        let indirect_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-meshlet-indirect"),
            size: u64::from(max_draws) * 2 * 20,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let visible_instances_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-meshlet-visible-inst"),
            size: u64::from(max_draws) * 2 * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX,
            mapped_at_creation: false,
        });
        let occluded_list_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-meshlet-occluded-list"),
            size: occluded_cap * 4,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let pass2_dispatch_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-meshlet-p2-dispatch"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT,
            mapped_at_creation: false,
        });
        let stats_size = std::mem::size_of::<MeshletCullStats>() as u64;
        let stats_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-meshlet-stats"),
            size: stats_size,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let stats_readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-meshlet-stats-rb"),
            size: stats_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let cull_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-meshlet-cull-u"),
            size: std::mem::size_of::<CullUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let raster_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-meshlet-raster-u"),
            size: std::mem::size_of::<RasterUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let cull_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-meshlet-cull-wgsl"),
            source: wgpu::ShaderSource::Wgsl(MESHLET_CULL_WGSL.into()),
        });
        let hiz = HizPyramid::new(device, width.max(1), height.max(1));
        let group_counts_dummy = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-meshlet-group-counts-dummy"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cull_bgl = create_cull_bgl(device);
        let cull_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-meshlet-cull-bg"),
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
        let cull_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-meshlet-cull-pl"),
            bind_group_layouts: &[Some(&cull_bgl)],
            immediate_size: 0,
        });
        let cull_pass1_pipeline = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-meshlet-cull-p1-pipe"),
            layout: Some(&cull_pl),
            module: &cull_shader,
            entry_point: Some("cs_cull_pass1"),
            compilation_options: Default::default(),
            cache: None,
        });
        let cull_pass2_pipeline = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-meshlet-cull-p2-pipe"),
            layout: Some(&cull_pl),
            module: &cull_shader,
            entry_point: Some("cs_cull_pass2"),
            compilation_options: Default::default(),
            cache: None,
        });
        let (prep_pass2_pipeline, prep_pass2_bg) =
            create_prep_pass2_pipeline(device, &stats_buf, &pass2_dispatch_buf, &occluded_list_buf);

        let raster_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-meshlet-raster-wgsl"),
            source: wgpu::ShaderSource::Wgsl(MESHLET_RASTER_WGSL.into()),
        });
        let raster_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-meshlet-raster-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let raster_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-meshlet-raster-bg"),
            layout: &raster_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: raster_uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: instance_buf.as_entire_binding() },
            ],
        });
        let raster_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-meshlet-raster-pl"),
            bind_group_layouts: &[Some(&raster_bgl)],
            immediate_size: 0,
        });
        let v_attrs = [
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 12,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x3,
            },
        ];
        let inst_id_attrs = [wgpu::VertexAttribute {
            offset: 0,
            shader_location: 2,
            format: wgpu::VertexFormat::Uint32,
        }];
        let raster_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-meshlet-raster-pipe"),
            layout: Some(&raster_pl),
            vertex: wgpu::VertexState {
                module: &raster_shader,
                entry_point: Some("vs_main"),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &v_attrs,
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: 4,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &inst_id_attrs,
                    }),
                ],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &raster_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: Some(wgpu::Face::Back),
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
        });

        let color_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-meshlet-color"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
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
            label: Some("aether-meshlet-depth"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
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
        let hiz_copy_bg = hiz.make_copy_bg(device, &depth_view);

        Ok(Self {
            cull_pass1_pipeline,
            cull_pass2_pipeline,
            prep_pass2_pipeline,
            prep_pass2_bg,
            raster_pipeline,
            cull_bind_group,
            raster_bind_group,
            cull_uniform_buf,
            raster_uniform_buf,
            vertex_buf,
            index_buf,
            instance_buf,
            visible_instances_buf,
            indirect_buf,
            _occluded_list_buf: occluded_list_buf,
            pass2_dispatch_buf,
            stats_buf,
            stats_readback_buf,
            color_tex,
            color_view,
            depth_view,
            hiz,
            hiz_copy_bg,
            prev_vp: Cell::new(None),
            meshlet_count,
            instance_count,
            max_draws,
            lod0_triangles_per_instance: dag.lod0_triangles,
            width: width.max(1),
            height: height.max(1),
        })
    }

    pub fn update_instances(&self, queue: &wgpu::Queue, instances: &[MeshletInstanceGpu]) {
        let count = instances.len().min(self.instance_count as usize);
        if count > 0 {
            queue.write_buffer(&self.instance_buf, 0, cast_slice(&instances[..count]));
        }
    }

    pub fn reset_hiz(&self) {
        self.prev_vp.set(None);
    }

    pub fn virtualized_triangles(&self) -> u64 {
        u64::from(self.lod0_triangles_per_instance) * u64::from(self.instance_count)
    }

    fn readback_stats_sync(&self, device: &wgpu::Device) -> Result<MeshletCullStats, RenderError> {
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

    fn encode_pass1_and_raster_setup(
        &self,
        queue: &wgpu::Queue,
        camera: Camera,
        light: Light,
        pixel_error_threshold: f32,
        weather_wind: [f32; 4],
    ) -> Mat4 {
        let aspect = self.width as f32 / self.height.max(1) as f32;
        let (vp, eye) = camera.view_proj(aspect);
        let proj_scale = 0.5 * self.height as f32 / (camera.fovy_deg.to_radians() * 0.5).tan().max(1e-4);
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
        let ldir = Vec3::from_array(light.direction).normalize_or_zero();
        let raster_u = RasterUniformsGpu {
            view_proj: vp.to_cols_array_2d(),
            camera_pos: [eye.x, eye.y, eye.z, 1.0],
            light_dir: [ldir.x, ldir.y, ldir.z, light.intensity],
            light_color: [light.color[0], light.color[1], light.color[2], 1.0],
            weather_wind,
        };

        let zero_stats = MeshletCullStats::default();
        queue.write_buffer(&self.cull_uniform_buf, 0, bytes_of(&cull_u));
        queue.write_buffer(&self.raster_uniform_buf, 0, bytes_of(&raster_u));
        queue.write_buffer(&self.stats_buf, 0, bytes_of(&zero_stats));
        vp
    }

    fn encode_pass1_cull(&self, enc: &mut wgpu::CommandEncoder) {
        let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("aether-meshlet-cull-p1"),
            timestamp_writes: None,
        });
        cpass.set_pipeline(&self.cull_pass1_pipeline);
        cpass.set_bind_group(0, &self.cull_bind_group, &[]);
        let total_jobs = self.meshlet_count * self.instance_count;
        cpass.dispatch_workgroups(total_jobs.div_ceil(64), 1, 1);
    }

    fn encode_pass2_cull(&self, enc: &mut wgpu::CommandEncoder) {
        {
            let mut prep = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-meshlet-prep-p2"),
                timestamp_writes: None,
            });
            prep.set_pipeline(&self.prep_pass2_pipeline);
            prep.set_bind_group(0, &self.prep_pass2_bg, &[]);
            prep.dispatch_workgroups(1, 1, 1);
        }
        {
            let mut cpass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-meshlet-cull-p2"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.cull_pass2_pipeline);
            cpass.set_bind_group(0, &self.cull_bind_group, &[]);
            cpass.dispatch_workgroups_indirect(&self.pass2_dispatch_buf, 0);
        }
    }

    /// Execute 2-pass GPU compute culling (DAG LOD + Frustum + Normal-Cone + 2-Pass Hi-Z) + GPU indirect rasterization.
    pub fn cull_and_render(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: Camera,
        light: Light,
        pixel_error_threshold: f32,
        weather_wind: [f32; 4],
    ) -> Result<MeshletCullStats, RenderError> {
        let vp = self.encode_pass1_and_raster_setup(queue, camera, light, pixel_error_threshold, weather_wind);
        let clear_color = wgpu::Color { r: 0.22, g: 0.36, b: 0.58, a: 1.0 };

        if device.features().contains(wgpu::Features::MULTI_DRAW_INDIRECT_COUNT) {
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-meshlet-2pass-enc"),
            });
            self.encode_pass1_cull(&mut enc);
            {
                let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("aether-meshlet-raster-pass1"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.color_view,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear_color), store: wgpu::StoreOp::Store },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth_view,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    ..Default::default()
                });
                rpass.set_pipeline(&self.raster_pipeline);
                rpass.set_bind_group(0, &self.raster_bind_group, &[]);
                rpass.set_vertex_buffer(0, self.vertex_buf.slice(..));
                rpass.set_vertex_buffer(1, self.visible_instances_buf.slice(..));
                rpass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                rpass.multi_draw_indexed_indirect_count(&self.indirect_buf, 0, &self.stats_buf, 36, self.max_draws);
            }
            self.hiz.build(&mut enc, &self.hiz_copy_bg);
            self.encode_pass2_cull(&mut enc);
            {
                let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("aether-meshlet-raster-pass2"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.color_view,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth_view,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    ..Default::default()
                });
                rpass.set_pipeline(&self.raster_pipeline);
                rpass.set_bind_group(0, &self.raster_bind_group, &[]);
                rpass.set_vertex_buffer(0, self.vertex_buf.slice(..));
                rpass.set_vertex_buffer(1, self.visible_instances_buf.slice(..));
                rpass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                rpass.multi_draw_indexed_indirect_count(
                    &self.indirect_buf,
                    u64::from(self.max_draws) * 20,
                    &self.stats_buf,
                    40,
                    self.max_draws,
                );
            }
            self.hiz.build(&mut enc, &self.hiz_copy_bg);
            enc.copy_buffer_to_buffer(
                &self.stats_buf,
                0,
                &self.stats_readback_buf,
                0,
                std::mem::size_of::<MeshletCullStats>() as u64,
            );
            queue.submit(Some(enc.finish()));
            let stats = self.readback_stats_sync(device)?;
            self.prev_vp.set(Some(vp));
            Ok(stats)
        } else {
            // Non-MULTI_DRAW_INDIRECT_COUNT fallback (e.g. WARP): read back Pass-1 and Pass-2 counts.
            let mut enc1 = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-meshlet-p1-cull-enc"),
            });
            self.encode_pass1_cull(&mut enc1);
            enc1.copy_buffer_to_buffer(
                &self.stats_buf,
                0,
                &self.stats_readback_buf,
                0,
                std::mem::size_of::<MeshletCullStats>() as u64,
            );
            queue.submit(Some(enc1.finish()));
            let s1 = self.readback_stats_sync(device)?;
            let p1_count = s1.pass1_visible().min(self.max_draws);

            let mut enc2 = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-meshlet-p1-raster-p2-cull-enc"),
            });
            {
                let mut rpass = enc2.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("aether-meshlet-raster-pass1-fb"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.color_view,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear_color), store: wgpu::StoreOp::Store },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth_view,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    ..Default::default()
                });
                rpass.set_pipeline(&self.raster_pipeline);
                rpass.set_bind_group(0, &self.raster_bind_group, &[]);
                rpass.set_vertex_buffer(0, self.vertex_buf.slice(..));
                rpass.set_vertex_buffer(1, self.visible_instances_buf.slice(..));
                rpass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                for slot in 0..p1_count {
                    rpass.draw_indexed_indirect(&self.indirect_buf, u64::from(slot) * 20);
                }
            }
            self.hiz.build(&mut enc2, &self.hiz_copy_bg);
            self.encode_pass2_cull(&mut enc2);
            enc2.copy_buffer_to_buffer(
                &self.stats_buf,
                0,
                &self.stats_readback_buf,
                0,
                std::mem::size_of::<MeshletCullStats>() as u64,
            );
            queue.submit(Some(enc2.finish()));
            let s2 = self.readback_stats_sync(device)?;
            let p2_count = s2.pass2_visible().min(self.max_draws);

            let mut enc3 = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-meshlet-p2-raster-enc"),
            });
            {
                let mut rpass = enc3.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("aether-meshlet-raster-pass2-fb"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.color_view,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth_view,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    ..Default::default()
                });
                rpass.set_pipeline(&self.raster_pipeline);
                rpass.set_bind_group(0, &self.raster_bind_group, &[]);
                rpass.set_vertex_buffer(0, self.vertex_buf.slice(..));
                rpass.set_vertex_buffer(1, self.visible_instances_buf.slice(..));
                rpass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                for slot in 0..p2_count {
                    rpass.draw_indexed_indirect(&self.indirect_buf, u64::from(self.max_draws + slot) * 20);
                }
            }
            self.hiz.build(&mut enc3, &self.hiz_copy_bg);
            queue.submit(Some(enc3.finish()));
            self.prev_vp.set(Some(vp));
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
            Ok(s2)
        }
    }

    /// True zero-CPU-stall GPU-driven 2-pass Hi-Z cull (DAG LOD + Frustum + Cone + 2-Pass Hi-Z) +
    /// `multi_draw_indexed_indirect_count` frame (DX12 & Vulkan).
    pub fn cull_and_render_gpu_driven(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: Camera,
        light: Light,
        pixel_error_threshold: f32,
        weather_wind: [f32; 4],
    ) {
        let vp = self.encode_pass1_and_raster_setup(queue, camera, light, pixel_error_threshold, weather_wind);
        let clear_color = wgpu::Color { r: 0.22, g: 0.36, b: 0.58, a: 1.0 };

        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-meshlet-gpu-driven-2pass"),
        });
        self.encode_pass1_cull(&mut enc);
        {
            let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-meshlet-raster-pass1"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.color_view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear_color), store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            rpass.set_pipeline(&self.raster_pipeline);
            rpass.set_bind_group(0, &self.raster_bind_group, &[]);
            rpass.set_vertex_buffer(0, self.vertex_buf.slice(..));
            rpass.set_vertex_buffer(1, self.visible_instances_buf.slice(..));
            rpass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);
            rpass.multi_draw_indexed_indirect_count(&self.indirect_buf, 0, &self.stats_buf, 36, self.max_draws);
        }
        self.hiz.build(&mut enc, &self.hiz_copy_bg);
        self.encode_pass2_cull(&mut enc);
        {
            let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-meshlet-raster-pass2"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.color_view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            rpass.set_pipeline(&self.raster_pipeline);
            rpass.set_bind_group(0, &self.raster_bind_group, &[]);
            rpass.set_vertex_buffer(0, self.vertex_buf.slice(..));
            rpass.set_vertex_buffer(1, self.visible_instances_buf.slice(..));
            rpass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);
            rpass.multi_draw_indexed_indirect_count(
                &self.indirect_buf,
                u64::from(self.max_draws) * 20,
                &self.stats_buf,
                40,
                self.max_draws,
            );
        }
        self.hiz.build(&mut enc, &self.hiz_copy_bg);
        queue.submit(Some(enc.finish()));
        self.prev_vp.set(Some(vp));
    }

    /// Read back rendered RGBA8 frame for pixel/coverage verification.
    pub fn capture_rgba(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Vec<u8>, RenderError> {
        let bytes_per_row = (self.width * 4).div_ceil(256) * 256;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-meshlet-rb"),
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

/// Metadata describing one material/pipeline group inside a unified `MicroMeshSceneGpu`.
#[derive(Clone)]
pub(crate) struct MicroMeshGroupMeta {
    pub material: Option<Arc<wgpu::BindGroup>>,
    pub double_sided: bool,
    pub alpha_masked: bool,
    pub alpha_blend: bool,
}

/// Unified multi-material GPU-driven MicroMesh scene integrated directly into `Renderer::draw_timed`.
///
/// Performs 2-pass Hi-Z GPU compute culling (DAG LOD, frustum, normal-cone, prior-frame Hi-Z,
/// and current-frame disocclusion re-test) and compacts per-material-group `DrawIndexedIndirect`
/// commands referencing `Renderer`'s own `instance_buf` and `temporal.prior_buffer`.
pub(crate) struct MicroMeshSceneGpu {
    cull_pass1_pipeline: wgpu::ComputePipeline,
    cull_pass2_pipeline: wgpu::ComputePipeline,
    prep_pass2_pipeline: wgpu::ComputePipeline,
    prep_pass2_bg: wgpu::BindGroup,
    cull_bgl: wgpu::BindGroupLayout,
    cull_bind_group: wgpu::BindGroup,
    cull_uniform_buf: wgpu::Buffer,
    pub vertex_buf: wgpu::Buffer,
    pub index_buf: wgpu::Buffer,
    meshlet_buf: wgpu::Buffer,
    pub instance_buf: wgpu::Buffer,
    pub indirect_buf: wgpu::Buffer,
    pub visible_instances_buf: wgpu::Buffer,
    occluded_list_buf: wgpu::Buffer,
    pass2_dispatch_buf: wgpu::Buffer,
    pub stats_buf: wgpu::Buffer,
    stats_readback_buf: wgpu::Buffer,
    pub group_counts_buf: wgpu::Buffer,
    hiz: HizPyramid,
    hiz_copy_bg: wgpu::BindGroup,
    prev_vp: Option<Mat4>,
    pub groups: Vec<MicroMeshGroupMeta>,
    pub meshlet_count: u32,
    pub instance_count: u32,
    pub group_stride: u32,
    pub lod0_triangles: u32,
    mesh_groups: Vec<u32>,
    snapshot_instances: Vec<MeshletInstanceGpu>,
    snapshot_jobs: Vec<[u32; 4]>,
    pub shared_geometry: bool,
}

pub(crate) struct MicroMeshInputSlice {
    pub vertices: std::ops::Range<usize>,
    pub indices: std::ops::Range<u32>,
    pub material: Option<Arc<wgpu::BindGroup>>,
    pub double_sided: bool,
    pub alpha_masked: bool,
    pub alpha_blend: bool,
}

impl MicroMeshSceneGpu {
    /// Build a unified multi-material MicroMesh DAG from `Renderer`'s indexed `DrawVertex` geometry.
    pub fn build(
        device: &wgpu::Device,
        render_width: u32,
        render_height: u32,
        depth_view: &wgpu::TextureView,
        all_draw_vertices: &[DrawVertex],
        all_draw_indices: &[u32],
        mesh_slices: &[MicroMeshInputSlice],
    ) -> Option<Self> {
        if mesh_slices.is_empty() {
            return None;
        }
        let mut dag_verts: Vec<DrawVertex> = Vec::new();
        let mut dag_indices: Vec<u32> = Vec::new();
        let mut dag_meshlets: Vec<MeshletGpu> = Vec::new();
        let mut groups: Vec<MicroMeshGroupMeta> = Vec::new();
        let mut group_map: HashMap<(usize, bool, bool, bool), u32> = HashMap::new();
        let mut mesh_groups: Vec<u32> = Vec::with_capacity(mesh_slices.len());
        let mut group_max_meshlets: Vec<u32> = Vec::new();
        let mut total_lod0_tris = 0u32;

        for (mesh_idx, slice) in mesh_slices.iter().enumerate() {
            let bg_ptr = slice.material.as_ref().map_or(0usize, |a| Arc::as_ptr(a) as usize);
            let gkey = (bg_ptr, slice.double_sided, slice.alpha_masked, slice.alpha_blend);
            let gid = *group_map.entry(gkey).or_insert_with(|| {
                let id = groups.len() as u32;
                groups.push(MicroMeshGroupMeta {
                    material: slice.material.clone(),
                    double_sided: slice.double_sided,
                    alpha_masked: slice.alpha_masked,
                    alpha_blend: slice.alpha_blend,
                });
                group_max_meshlets.push(0);
                id
            });
            mesh_groups.push(gid);

            let sub_verts = &all_draw_vertices[slice.vertices.clone()];
            let sub_indices = &all_draw_indices[slice.indices.start as usize..slice.indices.end as usize];
            let (_, lod0_tris, lod0_m) = append_mesh_dag(
                sub_verts,
                sub_indices,
                4,
                mesh_idx as f32,
                slice.double_sided,
                &mut dag_verts,
                &mut dag_indices,
                &mut dag_meshlets,
            );
            total_lod0_tris = total_lod0_tris.saturating_add(lod0_tris);
            group_max_meshlets[gid as usize] = group_max_meshlets[gid as usize].saturating_add(lod0_m.max(1));
        }

        if dag_meshlets.is_empty() || groups.is_empty() {
            return None;
        }

        let meshlet_count = dag_meshlets.len() as u32;
        let instance_count = mesh_slices.len() as u32;
        let group_stride = group_max_meshlets
            .iter()
            .copied()
            .max()
            .unwrap_or(1)
            .clamp(1, 65_536);
        let vertex_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-mm-scene-vb"),
            contents: cast_slice(&dag_verts),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
        });
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-mm-scene-ib"),
            contents: cast_slice(&dag_indices),
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::STORAGE,
        });
        let meshlet_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-mm-scene-meshlets"),
            contents: cast_slice(&dag_meshlets),
            usage: wgpu::BufferUsages::STORAGE,
        });
        Some(Self::new(
            device,
            render_width,
            render_height,
            depth_view,
            [vertex_buf, index_buf, meshlet_buf],
            groups,
            meshlet_count,
            instance_count,
            group_stride,
            total_lod0_tris,
            mesh_groups,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        render_width: u32,
        render_height: u32,
        depth_view: &wgpu::TextureView,
        [vertex_buf, index_buf, meshlet_buf]: [wgpu::Buffer; 3],
        groups: Vec<MicroMeshGroupMeta>,
        meshlet_count: u32,
        instance_count: u32,
        group_stride: u32,
        lod0_triangles: u32,
        mesh_groups: Vec<u32>,
    ) -> Self {
        let shared_geometry = mesh_groups.is_empty();
        let total_indirect = (groups.len() as u32).saturating_mul(group_stride);
        let occluded_cap = if shared_geometry {
            u64::from(meshlet_count.next_power_of_two())
        } else {
            u64::from(meshlet_count).clamp(1, 1_048_576)
        };
        let instance_capacity = if shared_geometry {
            instance_count.next_power_of_two()
        } else {
            instance_count.max(1)
        };
        let instance_buf_size =
            u64::from(instance_capacity) * std::mem::size_of::<MeshletInstanceGpu>() as u64;
        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-mm-scene-insts"),
            size: instance_buf_size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Disjoint Pass-1 [0..G*group_stride) and Pass-2 [G*group_stride..2*G*group_stride).
        let indirect_buf_size = u64::from(total_indirect.max(1)) * 2 * 20;
        let indirect_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-mm-scene-indirect"),
            size: indirect_buf_size,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let visible_instances_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-mm-scene-vis"),
            size: if shared_geometry {
                u64::from(instance_capacity) * 16
            } else {
                16
            },
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let occluded_list_size = occluded_cap * 4;
        let occluded_list_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-mm-scene-occluded"),
            size: occluded_list_size,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let pass2_dispatch_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-mm-scene-p2-dispatch"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT,
            mapped_at_creation: false,
        });
        let stats_size = std::mem::size_of::<MeshletCullStats>() as u64;
        let stats_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-mm-scene-stats"),
            size: stats_size,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let stats_readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-mm-scene-stats-rb"),
            size: stats_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let group_counts_size = (groups.len().max(1) * 2 * 4) as u64;
        let group_counts_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-mm-scene-gcounts"),
            size: group_counts_size,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cull_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-mm-scene-cull-u"),
            size: std::mem::size_of::<CullUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let hiz = HizPyramid::new(device, render_width.max(1), render_height.max(1));
        let hiz_copy_bg = hiz.make_copy_bg(device, depth_view);
        let cull_bgl = create_cull_bgl(device);
        let cull_bind_group = Self::make_cull_bg(
            device,
            &cull_bgl,
            &cull_uniform_buf,
            &meshlet_buf,
            &instance_buf,
            &indirect_buf,
            &visible_instances_buf,
            &stats_buf,
            &hiz.full_view,
            &group_counts_buf,
            &occluded_list_buf,
        );
        let cull_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-mm-scene-cull-wgsl"),
            source: wgpu::ShaderSource::Wgsl(MESHLET_CULL_WGSL.into()),
        });
        let cull_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-mm-scene-cull-pl"),
            bind_group_layouts: &[Some(&cull_bgl)],
            immediate_size: 0,
        });
        let cull_pass1_pipeline = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-mm-scene-cull-p1-pipe"),
            layout: Some(&cull_pl),
            module: &cull_shader,
            entry_point: Some("cs_cull_pass1"),
            compilation_options: Default::default(),
            cache: None,
        });
        let cull_pass2_pipeline = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-mm-scene-cull-p2-pipe"),
            layout: Some(&cull_pl),
            module: &cull_shader,
            entry_point: Some("cs_cull_pass2"),
            compilation_options: Default::default(),
            cache: None,
        });
        let (prep_pass2_pipeline, prep_pass2_bg) =
            create_prep_pass2_pipeline(device, &stats_buf, &pass2_dispatch_buf, &occluded_list_buf);

        Self {
            cull_pass1_pipeline,
            cull_pass2_pipeline,
            prep_pass2_pipeline,
            prep_pass2_bg,
            cull_bgl,
            cull_bind_group,
            cull_uniform_buf,
            vertex_buf,
            index_buf,
            meshlet_buf,
            instance_buf,
            indirect_buf,
            visible_instances_buf,
            occluded_list_buf,
            pass2_dispatch_buf,
            stats_buf,
            stats_readback_buf,
            group_counts_buf,
            hiz,
            hiz_copy_bg,
            prev_vp: None,
            groups,
            meshlet_count,
            instance_count,
            group_stride,
            lod0_triangles,
            mesh_groups,
            snapshot_instances: Vec::new(),
            snapshot_jobs: Vec::new(),
            shared_geometry,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_cull_bg(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform_buf: &wgpu::Buffer,
        meshlet_buf: &wgpu::Buffer,
        instance_buf: &wgpu::Buffer,
        indirect_buf: &wgpu::Buffer,
        visible_instances_buf: &wgpu::Buffer,
        stats_buf: &wgpu::Buffer,
        hiz_view: &wgpu::TextureView,
        group_counts_buf: &wgpu::Buffer,
        occluded_list_buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-mm-scene-cull-bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: meshlet_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: instance_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: indirect_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: visible_instances_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: stats_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(hiz_view) },
                wgpu::BindGroupEntry { binding: 7, resource: group_counts_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 8, resource: occluded_list_buf.as_entire_binding() },
            ],
        })
    }

    pub fn resize_hiz(&mut self, device: &wgpu::Device, w: u32, h: u32, depth_view: &wgpu::TextureView) {
        self.hiz = HizPyramid::new(device, w.max(1), h.max(1));
        self.hiz_copy_bg = self.hiz.make_copy_bg(device, depth_view);
        self.rebind_cull(device);
        self.prev_vp = None;
    }

    fn rebind_cull(&mut self, device: &wgpu::Device) {
        self.cull_bind_group = Self::make_cull_bg(
            device,
            &self.cull_bgl,
            &self.cull_uniform_buf,
            &self.meshlet_buf,
            &self.instance_buf,
            &self.indirect_buf,
            &self.visible_instances_buf,
            &self.stats_buf,
            &self.hiz.full_view,
            &self.group_counts_buf,
            &self.occluded_list_buf,
        );
    }

    pub fn sync_snapshot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        [vertices, indices, meshlets]: [wgpu::Buffer; 3],
        frame: &crate::snapshot_micromesh::SnapshotFrame,
    ) -> (bool, u64) {
        let geometry_changed = self.vertex_buf != vertices
            || self.index_buf != indices
            || self.meshlet_buf != meshlets;
        if geometry_changed {
            [self.vertex_buf, self.index_buf, self.meshlet_buf] = [vertices, indices, meshlets];
        }
        let grow = |buf: &mut wgpu::Buffer, size, usage| {
            if size <= buf.size() {
                return false;
            }
            *buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: usage | wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            true
        };
        let count = frame.instances.len() as u32;
        let instance_capacity = u64::from(count.next_power_of_two());
        let inst_replaced = grow(
            &mut self.instance_buf,
            instance_capacity * size_of::<MeshletInstanceGpu>() as u64,
            wgpu::BufferUsages::COPY_DST,
        );
        let jobs_replaced = grow(
            &mut self.visible_instances_buf,
            instance_capacity * size_of::<[u32; 4]>() as u64,
            wgpu::BufferUsages::COPY_DST,
        );
        let indirect_replaced = grow(
            &mut self.indirect_buf,
            u64::from(frame.group_stride) * frame.groups.len() as u64 * 2 * 20,
            wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
        );
        let occluded_replaced = grow(
            &mut self.occluded_list_buf,
            u64::from(frame.total_jobs.next_power_of_two()) * 4,
            wgpu::BufferUsages::empty(),
        );
        if occluded_replaced {
            (self.prep_pass2_pipeline, self.prep_pass2_bg) = create_prep_pass2_pipeline(
                device,
                &self.stats_buf,
                &self.pass2_dispatch_buf,
                &self.occluded_list_buf,
            );
        }
        let group_count_changed = self.groups.len() != frame.groups.len();
        if group_count_changed {
            self.group_counts_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-mm-scene-gcounts"),
                size: frame.groups.len() as u64 * 8,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::INDIRECT
                    | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        let vis_binding_changed = geometry_changed
            || inst_replaced
            || jobs_replaced
            || indirect_replaced
            || group_count_changed
            || self.group_stride != frame.group_stride;
        if vis_binding_changed || occluded_replaced {
            self.rebind_cull(device);
        }
        self.group_stride = frame.group_stride;
        self.groups.clone_from(&frame.groups);
        self.instance_count = count;
        self.meshlet_count = frame.total_jobs;
        self.lod0_triangles = frame.lod0_triangles;
        let instance_bytes = crate::snapshot_micromesh::write_changes(
            queue,
            &self.instance_buf,
            &mut self.snapshot_instances,
            &frame.instances,
            inst_replaced,
        );
        let job_bytes = crate::snapshot_micromesh::write_changes(
            queue,
            &self.visible_instances_buf,
            &mut self.snapshot_jobs,
            &frame.jobs,
            jobs_replaced,
        );
        (vis_binding_changed, instance_bytes + job_bytes)
    }

    pub fn reset_hiz(&mut self) {
        self.prev_vp = None;
    }

    pub fn tracked_vram_bytes(&self) -> u64 {
        let mut hiz_bytes = 0u64;
        let mut mw = self.hiz.width;
        let mut mh = self.hiz.height;
        for _ in 0..self.hiz.mip_count {
            hiz_bytes += u64::from(mw) * u64::from(mh) * 4;
            mw = (mw / 2).max(1);
            mh = (mh / 2).max(1);
        }
        hiz_bytes
            + [
                &self.vertex_buf,
                &self.index_buf,
                &self.meshlet_buf,
                &self.instance_buf,
                &self.indirect_buf,
                &self.visible_instances_buf,
                &self.occluded_list_buf,
                &self.pass2_dispatch_buf,
                &self.stats_buf,
                &self.stats_readback_buf,
                &self.group_counts_buf,
                &self.cull_uniform_buf,
            ]
            .into_iter()
            .map(wgpu::Buffer::size)
            .sum::<u64>()
    }

    /// Upload current instance transforms & dispatch Pass-1 GPU compute cull
    /// (LOD + Frustum + Cone + prior-frame Hi-Z).
    #[allow(clippy::too_many_arguments)]
    pub fn cull_pass1(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        vp: Mat4,
        eye: Vec3,
        fovy_deg: f32,
        znear: f32,
        render_height: u32,
        instances: &[MeshInstance],
        pixel_error: f32,
    ) {
        let active_insts = instances.len().min(self.instance_count as usize);
        if active_insts == 0 {
            return;
        }
        let mut gpu_insts = Vec::with_capacity(active_insts);
        for (i, inst) in instances.iter().take(active_insts).enumerate() {
            let gid = self.mesh_groups[i];
            gpu_insts.push(MeshletInstanceGpu::from_instance(inst, 1.0, gid as f32));
        }
        self.cull_pass1_raw(
            queue,
            encoder,
            vp,
            eye,
            fovy_deg,
            znear,
            render_height,
            &gpu_insts,
            pixel_error,
        );
    }

    /// Upload arbitrary 4x4 GPU instances (assigning `mesh_groups[i]` automatically) & dispatch
    /// Pass-1 GPU compute cull (LOD + Frustum + Cone + prior-frame Hi-Z).
    #[allow(clippy::too_many_arguments)]
    pub fn cull_pass1_raw(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        vp: Mat4,
        eye: Vec3,
        fovy_deg: f32,
        znear: f32,
        render_height: u32,
        instances: &[MeshletInstanceGpu],
        pixel_error: f32,
    ) {
        let active_insts = instances.len().min(self.instance_count as usize);
        if active_insts == 0 {
            return;
        }
        let mut gpu_insts = Vec::with_capacity(active_insts);
        for (i, inst) in instances.iter().take(active_insts).enumerate() {
            let mut copy = *inst;
            copy.roughness_scale[3] = self.mesh_groups[i] as f32;
            gpu_insts.push(copy);
        }
        queue.write_buffer(&self.instance_buf, 0, cast_slice(&gpu_insts));

        self.dispatch_pass1(
            queue,
            encoder,
            vp,
            eye,
            fovy_deg,
            znear,
            render_height,
            active_insts as u32,
            pixel_error,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_pass1(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        vp: Mat4,
        eye: Vec3,
        fovy_deg: f32,
        znear: f32,
        render_height: u32,
        active_insts: u32,
        pixel_error: f32,
    ) {
        let proj_scale = 0.5 * render_height.max(1) as f32 / (fovy_deg.to_radians() * 0.5).tan().max(1e-4);
        let (prev_vp, hiz_en) = match self.prev_vp {
            Some(p) => (p, 1.0),
            None => (vp, 0.0),
        };
        let cull_u = CullUniformsGpu {
            view_proj: vp.to_cols_array_2d(),
            prev_view_proj: prev_vp.to_cols_array_2d(),
            frustum_planes: extract_frustum_planes(vp),
            camera_pos_fov_scale: [eye.x, eye.y, eye.z, proj_scale],
            params: [pixel_error.max(0.1), znear.max(0.01), 1.0, 1.0],
            hiz_params: [
                hiz_en,
                self.hiz.width as f32,
                self.hiz.height as f32,
                self.hiz.mip_count.saturating_sub(1) as f32,
            ],
            counts: [
                self.meshlet_count,
                active_insts,
                if self.shared_geometry {
                    0
                } else {
                    self.group_stride
                },
                self.group_stride,
            ],
        };
        let zero_stats = MeshletCullStats::default();
        let zero_counts = vec![0u32; self.groups.len().max(1) * 2];
        queue.write_buffer(&self.cull_uniform_buf, 0, bytes_of(&cull_u));
        queue.write_buffer(&self.stats_buf, 0, bytes_of(&zero_stats));
        queue.write_buffer(&self.group_counts_buf, 0, cast_slice(&zero_counts));

        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("aether-mm-scene-cull-p1"),
            timestamp_writes: None,
        });
        cpass.set_pipeline(&self.cull_pass1_pipeline);
        cpass.set_bind_group(0, &self.cull_bind_group, &[]);
        cpass.dispatch_workgroups(self.meshlet_count.div_ceil(64), 1, 1);
    }

    /// Dispatch Pass-2 indirect Hi-Z disocclusion re-test against current-frame Hi-Z.
    pub fn cull_pass2(&self, encoder: &mut wgpu::CommandEncoder) {
        {
            let mut prep = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-mm-scene-prep-p2"),
                timestamp_writes: None,
            });
            prep.set_pipeline(&self.prep_pass2_pipeline);
            prep.set_bind_group(0, &self.prep_pass2_bg, &[]);
            prep.dispatch_workgroups(1, 1, 1);
        }
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-mm-scene-cull-p2"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.cull_pass2_pipeline);
            cpass.set_bind_group(0, &self.cull_bind_group, &[]);
            cpass.dispatch_workgroups_indirect(&self.pass2_dispatch_buf, 0);
        }
    }

    /// Build current-frame Hi-Z pyramid from Pass-1 depth without advancing `prev_vp` yet.
    pub fn build_hiz_current(&self, encoder: &mut wgpu::CommandEncoder) {
        self.hiz.build(encoder, &self.hiz_copy_bg);
    }

    /// Rebuild Hi-Z pyramid after Pass 2 and record `vp` as next frame's `prev_vp`.
    pub fn build_hiz(&mut self, encoder: &mut wgpu::CommandEncoder, vp: Mat4) {
        self.hiz.build(encoder, &self.hiz_copy_bg);
        self.prev_vp = Some(vp);
    }

    pub fn readback_stats(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<MeshletCullStats, RenderError> {
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(
            &self.stats_buf,
            0,
            &self.stats_readback_buf,
            0,
            std::mem::size_of::<MeshletCullStats>() as u64,
        );
        queue.submit(Some(enc.finish()));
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
}

/// Binary magic tag for cooked `.apak` virtualized meshlet DAG pages (`"AMLP"`).
pub const MESHLET_PAGE_MAGIC: [u8; 4] = *b"AMLP";

/// Fixed target cluster page size (64 KB) for GPU virtualized geometry streaming.
pub const MESHLET_PAGE_TARGET_BYTES: usize = 64 * 1024;

/// Metadata header for a single streamable meshlet cluster page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshletPageHeader {
    pub page_id: u32,
    pub lod_level: u32,
    pub cluster_offset: u32,
    pub cluster_count: u32,
    pub bounds_center: [f32; 3],
    pub bounds_radius: f32,
    pub max_error: f32,
    pub payload_bytes: u32,
}

/// Streamable 64 KB-aligned virtualized meshlet page ready for `.apak` storage or GPU upload.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshletPage {
    pub header: MeshletPageHeader,
    pub payload: Vec<u8>,
}

/// Real-time telemetry from [`MeshletPageStreamer`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshletStreamingStats {
    pub budget_bytes: u64,
    pub resident_bytes: u64,
    pub total_pages: u32,
    pub resident_pages: u32,
    pub active_lod_clusters: u32,
    pub pages_streamed_total: u64,
    pub evictions_total: u64,
}

/// Nanite-class LRU GPU cluster page streamer with continuous screen-space error LOD cuts
/// and strict VRAM budget eviction.
#[derive(Clone, Debug)]
pub struct MeshletPageStreamer {
    budget_bytes: u64,
    pages: Vec<MeshletPageHeader>,
    resident: HashMap<u32, u64>,
    resident_bytes: u64,
    frame_clock: u64,
    pages_streamed_total: u64,
    evictions_total: u64,
    last_active_clusters: u32,
}

impl Default for MeshletPageStreamer {
    fn default() -> Self {
        Self::new(256 * 1024 * 1024)
    }
}

impl MeshletPageStreamer {
    pub fn new(budget_bytes: u64) -> Self {
        Self {
            budget_bytes: budget_bytes.max(16 * 1024),
            pages: Vec::new(),
            resident: HashMap::new(),
            resident_bytes: 0,
            frame_clock: 0,
            pages_streamed_total: 0,
            evictions_total: 0,
            last_active_clusters: 0,
        }
    }

    pub fn set_budget_bytes(&mut self, budget_bytes: u64) {
        self.budget_bytes = budget_bytes.max(16 * 1024);
        self.enforce_budget();
    }

    /// Partition a [`MeshletDag`] into streamable 64 KB cluster pages and cook binary payloads.
    pub fn cook_meshlet_pages(dag: &MeshletDag) -> Vec<MeshletPage> {
        let cluster_stride = std::mem::size_of::<MeshletGpu>().max(64);
        let clusters_per_page = (MESHLET_PAGE_TARGET_BYTES / cluster_stride).clamp(1, 256);
        let mut out = Vec::new();
        for (page_idx, chunk) in dag.meshlets.chunks(clusters_per_page).enumerate() {
            let mut center = Vec3::ZERO;
            let mut max_err = 0.0_f32;
            let mut lod_level = 0u32;
            for m in chunk {
                center += Vec3::new(m.sphere[0], m.sphere[1], m.sphere[2]);
                max_err = max_err.max(m.error_lod[0]);
                lod_level = lod_level.max(m.error_lod[2].max(0.0) as u32);
            }
            if !chunk.is_empty() {
                center /= chunk.len() as f32;
            }
            let mut radius = 0.1_f32;
            for m in chunk {
                let d = (Vec3::new(m.sphere[0], m.sphere[1], m.sphere[2]) - center).length()
                    + m.sphere[3].max(0.05);
                radius = radius.max(d);
            }
            let payload = cast_slice(chunk).to_vec();
            out.push(MeshletPage {
                header: MeshletPageHeader {
                    page_id: page_idx as u32,
                    lod_level,
                    cluster_offset: (page_idx * clusters_per_page) as u32,
                    cluster_count: chunk.len() as u32,
                    bounds_center: center.to_array(),
                    bounds_radius: radius,
                    max_error: max_err,
                    payload_bytes: payload.len() as u32,
                },
                payload,
            });
        }
        out
    }

    /// Serialize cooked meshlet pages into a compact binary `.apak` geometry stream blob.
    pub fn serialize_pages(pages: &[MeshletPage]) -> Vec<u8> {
        let mut buf = Vec::with_capacity(16 + pages.len() * 64);
        buf.extend_from_slice(&MESHLET_PAGE_MAGIC);
        buf.extend_from_slice(&(pages.len() as u32).to_le_bytes());
        for p in pages {
            buf.extend_from_slice(&p.header.page_id.to_le_bytes());
            buf.extend_from_slice(&p.header.lod_level.to_le_bytes());
            buf.extend_from_slice(&p.header.cluster_offset.to_le_bytes());
            buf.extend_from_slice(&p.header.cluster_count.to_le_bytes());
            for c in p.header.bounds_center {
                buf.extend_from_slice(&c.to_le_bytes());
            }
            buf.extend_from_slice(&p.header.bounds_radius.to_le_bytes());
            buf.extend_from_slice(&p.header.max_error.to_le_bytes());
            buf.extend_from_slice(&(p.payload.len() as u32).to_le_bytes());
            buf.extend_from_slice(&p.payload);
        }
        buf
    }

    /// Deserialize cooked meshlet pages from an `.apak` geometry stream blob.
    pub fn deserialize_pages(bytes: &[u8]) -> Result<Vec<MeshletPage>, String> {
        if bytes.len() < 8 || bytes[0..4] != MESHLET_PAGE_MAGIC {
            return Err("invalid AMLP meshlet page stream header".to_string());
        }
        let count = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        let mut cursor = 8usize;
        let mut pages = Vec::with_capacity(count);
        let read_u32 = |c: &mut usize| -> Result<u32, String> {
            if *c + 4 > bytes.len() {
                return Err("truncated AMLP meshlet page stream".to_string());
            }
            let v = u32::from_le_bytes(bytes[*c..*c + 4].try_into().unwrap());
            *c += 4;
            Ok(v)
        };
        let read_f32 = |c: &mut usize| -> Result<f32, String> {
            Ok(f32::from_bits(read_u32(c)?))
        };
        for _ in 0..count {
            let page_id = read_u32(&mut cursor)?;
            let lod_level = read_u32(&mut cursor)?;
            let cluster_offset = read_u32(&mut cursor)?;
            let cluster_count = read_u32(&mut cursor)?;
            let bounds_center = [
                read_f32(&mut cursor)?,
                read_f32(&mut cursor)?,
                read_f32(&mut cursor)?,
            ];
            let bounds_radius = read_f32(&mut cursor)?;
            let max_error = read_f32(&mut cursor)?;
            let payload_bytes = read_u32(&mut cursor)?;
            let end = cursor + payload_bytes as usize;
            if end > bytes.len() {
                return Err("truncated AMLP meshlet page payload".to_string());
            }
            let payload = bytes[cursor..end].to_vec();
            cursor = end;
            pages.push(MeshletPage {
                header: MeshletPageHeader {
                    page_id,
                    lod_level,
                    cluster_offset,
                    cluster_count,
                    bounds_center,
                    bounds_radius,
                    max_error,
                    payload_bytes,
                },
                payload,
            });
        }
        Ok(pages)
    }

    pub fn register_pages(&mut self, pages: &[MeshletPage]) {
        self.pages = pages.iter().map(|p| p.header).collect();
        self.resident.clear();
        self.resident_bytes = 0;
        self.last_active_clusters = 0;
    }

    /// Evaluate continuous screen-space error LOD cut and promote/evict LRU cluster pages.
    pub fn stream_frame(
        &mut self,
        camera_pos: [f32; 3],
        fovy_deg: f32,
        screen_height: u32,
        error_threshold_px: f32,
    ) -> MeshletStreamingStats {
        self.frame_clock = self.frame_clock.saturating_add(1);
        let cam = Vec3::from_array(camera_pos);
        let proj_scale =
            (screen_height.max(1) as f32) / (2.0 * (fovy_deg.to_radians() * 0.5).tan().max(0.05));
        let mut active_clusters = 0u32;

        let mut needed: Vec<(f32, MeshletPageHeader)> = Vec::new();
        for &hdr in &self.pages {
            let dist = ((Vec3::from_array(hdr.bounds_center) - cam).length() - hdr.bounds_radius)
                .max(0.25);
            let screen_err = (hdr.max_error.max(0.002) * proj_scale) / dist;
            if screen_err >= error_threshold_px.max(0.25) || hdr.lod_level == 0 {
                needed.push((screen_err, hdr));
            }
        }
        needed.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(Ordering::Equal));

        for (_err, hdr) in needed {
            let bytes = u64::from(hdr.payload_bytes.max(64));
            if let Some(ts) = self.resident.get_mut(&hdr.page_id) {
                *ts = self.frame_clock;
                active_clusters = active_clusters.saturating_add(hdr.cluster_count);
                continue;
            }
            if bytes <= self.budget_bytes {
                while self.resident_bytes + bytes > self.budget_bytes {
                    if !self.evict_oldest() {
                        break;
                    }
                }
                if self.resident_bytes + bytes <= self.budget_bytes {
                    self.resident.insert(hdr.page_id, self.frame_clock);
                    self.resident_bytes += bytes;
                    self.pages_streamed_total += 1;
                    active_clusters = active_clusters.saturating_add(hdr.cluster_count);
                }
            }
        }
        self.last_active_clusters = active_clusters;
        self.stats()
    }

    fn evict_oldest(&mut self) -> bool {
        let Some((&oldest_id, _)) = self.resident.iter().min_by_key(|(_, &ts)| ts) else {
            return false;
        };
        self.resident.remove(&oldest_id);
        let sz = self
            .pages
            .iter()
            .find(|p| p.page_id == oldest_id)
            .map_or(0, |p| u64::from(p.payload_bytes.max(64)));
        self.resident_bytes = self.resident_bytes.saturating_sub(sz);
        self.evictions_total += 1;
        true
    }

    fn enforce_budget(&mut self) {
        while self.resident_bytes > self.budget_bytes {
            if !self.evict_oldest() {
                break;
            }
        }
    }

    pub fn stats(&self) -> MeshletStreamingStats {
        MeshletStreamingStats {
            budget_bytes: self.budget_bytes,
            resident_bytes: self.resident_bytes,
            total_pages: self.pages.len() as u32,
            resident_pages: self.resident.len() as u32,
            active_lod_clusters: self.last_active_clusters,
            pages_streamed_total: self.pages_streamed_total,
            evictions_total: self.evictions_total,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundary_locked_qem_preserves_open_grid_seams_zero_cracks() {
        // Build a 16x16 open heightfield patch (512 triangles) whose perimeter edges are open boundaries.
        let n = 16usize;
        let mut verts = Vec::with_capacity((n + 1) * (n + 1));
        let mut indices = Vec::with_capacity(n * n * 6);
        for z in 0..=n {
            for x in 0..=n {
                let fx = x as f32 / n as f32;
                let fz = z as f32 / n as f32;
                let y = (fx * std::f32::consts::TAU).sin() * (fz * std::f32::consts::TAU).cos() * 0.25;
                verts.push(Vertex {
                    position: [fx * 4.0, y, fz * 4.0],
                    normal: [0.0, 1.0, 0.0],
                });
            }
        }
        let stride = (n + 1) as u32;
        for z in 0..n as u32 {
            for x in 0..n as u32 {
                let i = z * stride + x;
                indices.extend_from_slice(&[i, i + 1, i + stride, i + 1, i + stride + 1, i + stride]);
            }
        }
        let orig_boundaries: Vec<[f32; 3]> = verts
            .iter()
            .enumerate()
            .filter(|(idx, _)| {
                let x = idx % (n + 1);
                let z = idx / (n + 1);
                x == 0 || x == n || z == 0 || z == n
            })
            .map(|(_, v)| v.position)
            .collect();

        let (simp_v, simp_i, err) = decimate_for_dag_level(&verts, &indices, 0.35);
        assert!(simp_i.len() < indices.len(), "QEM must decimate interior triangles");
        assert!(err >= 0.0 && err.is_finite());

        // Every original perimeter boundary vertex must remain at its EXACT coordinate (zero seam cracks!).
        for bp in &orig_boundaries {
            let found = simp_v.iter().any(|v| {
                (v.position[0] - bp[0]).abs() < 1e-6
                    && (v.position[1] - bp[1]).abs() < 1e-6
                    && (v.position[2] - bp[2]).abs() < 1e-6
            });
            assert!(found, "boundary vertex {bp:?} was moved or deleted by QEM decimation!");
        }
    }

    #[test]
    fn meshlet_dag_respects_hardware_limits_and_monotonic_parent_error() {
        let (verts, indices) = generate_displaced_icosphere(32, 64, 1.0, 0.08);
        let dag = build_meshlet_dag(&verts, &indices, 5);
        assert!(dag.lod_levels >= 3, "expected multi-level DAG, got {}", dag.lod_levels);
        assert_eq!(dag.lod0_triangles as usize, indices.len() / 3);
        for m in &dag.meshlets {
            assert!(m.draw_info[3] <= MAX_MESHLET_TRIANGLES as u32);
            assert!(
                m.error_lod[1] > m.error_lod[0],
                "parent error must strictly exceed self error: {} vs {}",
                m.error_lod[1],
                m.error_lod[0]
            );
            assert!(m.parent_sphere[3] >= m.sphere[3] - 1e-4);
        }
    }

    #[test]
    fn gpu_meshlet_hiz_occlusion_culling_culls_hidden_clusters_behind_occluder() {
        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(
            wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        ));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("meshlet-hiz-test"),
            required_features: adapter.features() & wgpu::Features::MULTI_DRAW_INDIRECT_COUNT,
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        }))
        .expect("device");

        let (verts, indices) = generate_displaced_icosphere(24, 48, 1.0, 0.04);
        let dag = build_meshlet_dag(&verts, &indices, 4);
        // Instance 0 is a huge near occluder (scale 4.0 at z = -5), instances 1..9 are completely hidden behind it at z = -12..-24!
        let mut insts = vec![MeshletInstanceGpu::from_instance(
            &MeshInstance::dielectric([0.0, 0.0, -5.0], 4.0, [0.5, 0.5, 0.5], 0.6),
            1.0,
            0.0,
        )];
        for i in 0..8 {
            insts.push(MeshletInstanceGpu::from_instance(
                &MeshInstance::dielectric(
                    [(i as f32 - 3.5) * 0.25, 0.0, -12.0 - i as f32 * 1.5],
                    0.8,
                    [0.8, 0.3, 0.2],
                    0.5,
                ),
                1.0,
                0.0,
            ));
        }

        let engine = MeshletGpuEngine::new(&device, &dag, &insts, 640, 360).expect("engine");
        let cam = Camera {
            eye: [0.0, 0.0, 2.0],
            target: [0.0, 0.0, -10.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 200.0,
        };
        // Frame 1: Hi-Z not yet populated -> occlusion_culled == 0.
        let s1 = engine
            .cull_and_render(&device, &queue, cam, Light::default(), 1.5, [0.0; 4])
            .expect("frame 1");
        assert_eq!(s1.occlusion_culled, 0, "frame 1 must not occlude before Hi-Z exists");

        // Frame 2: Hi-Z populated from frame 1's depth -> clusters behind the giant sphere are occlusion-culled!
        let s2 = engine
            .cull_and_render(&device, &queue, cam, Light::default(), 1.5, [0.0; 4])
            .expect("frame 2");
        assert!(
            s2.occlusion_culled > 0,
            "Hi-Z depth pyramid must occlusion-cull hidden clusters behind the occluder: {s2:?}"
        );
        assert!(
            s2.visible_meshlets < s1.visible_meshlets,
            "Hi-Z must reduce drawn meshlets on frame 2: {} vs {}",
            s2.visible_meshlets,
            s1.visible_meshlets
        );
    }

    #[test]
    fn gpu_meshlet_culling_and_indirect_render_culls_frustum_cone_and_lod() {
        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(
            wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        ));
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .ok() else {
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("meshlet-test"),
            required_features: adapter.features() & wgpu::Features::MULTI_DRAW_INDIRECT_COUNT,
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        }))
        .expect("device");

        let (verts, indices) = generate_displaced_icosphere(40, 80, 1.0, 0.07);
        let dag = build_meshlet_dag(&verts, &indices, 5);
        // 16 instances: near, far, and behind camera (frustum culled).
        let mut insts = Vec::new();
        for i in 0..16 {
            let z = match i {
                0..=3 => -4.0 - i as f32 * 2.0,    // near -> LOD0
                4..=9 => -45.0 - i as f32 * 15.0,  // far -> coarse LOD
                _ => 25.0 + i as f32 * 4.0,        // behind camera -> frustum culled
            };
            let x = ((i % 4) as f32 - 1.5) * 2.5;
            insts.push(MeshletInstanceGpu::from_instance(
                &MeshInstance::dielectric([x, 0.0, z], 1.0, [0.7, 0.55, 0.4], 0.45),
                1.0,
                0.0,
            ));
        }

        let engine = MeshletGpuEngine::new(&device, &dag, &insts, 640, 360).expect("engine");
        let cam = Camera {
            eye: [0.0, 1.2, 4.0],
            target: [0.0, 0.0, -10.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 400.0,
        };
        let stats = engine
            .cull_and_render(&device, &queue, cam, Light::default(), 1.5, [0.0; 4])
            .expect("cull_and_render");
        assert!(stats.total_tested > 0);
        assert!(stats.visible_meshlets > 0, "must render visible clusters");
        assert!(stats.frustum_culled > 0, "behind-camera instances must frustum cull");
        assert!(stats.lod_culled > 0, "DAG LOD cut must cull non-active levels");
        assert!(stats.cone_culled > 0, "backface normal cones must cull clusters");
        assert!(stats.lod0_drawn > 0 && stats.lod_coarse_drawn > 0, "must mix LOD0 near and coarse far: {stats:?}");
        assert!(
            u64::from(stats.visible_triangles) < engine.virtualized_triangles() / 2,
            "virtualized culling must reduce rendered triangles dramatically: {} vs {}",
            stats.visible_triangles,
            engine.virtualized_triangles()
        );
        let rgba = engine.capture_rgba(&device, &queue).expect("capture");
        let lit_pixels = rgba.as_chunks::<4>().0.iter().filter(|p| p[0] > 25 || p[1] > 25 || p[2] > 25).count();
        assert!(lit_pixels > 500, "rendered meshlet frame must contain shaded geometry: {lit_pixels}");
    }

    fn run_meshlet_2pass_hiz_disocclusion(backends: wgpu::Backends, label: &str) {
        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(backends));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("meshlet-2pass-hiz-test"),
            required_features: adapter.features() & wgpu::Features::MULTI_DRAW_INDIRECT_COUNT,
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        }))
        .expect("device");

        let (verts, indices) = generate_displaced_icosphere(24, 48, 1.0, 0.04);
        let dag = build_meshlet_dag(&verts, &indices, 4);

        let occluder_in_front = MeshletInstanceGpu::from_instance(
            &MeshInstance::dielectric([0.0, 0.0, 2.0], 3.2, [0.85, 0.2, 0.2], 0.4),
            1.0,
            0.0,
        );
        let center_target = MeshletInstanceGpu::from_instance(
            &MeshInstance::dielectric([0.0, 0.0, -2.5], 0.85, [0.15, 0.9, 0.2], 0.35),
            1.0,
            0.0,
        );
        let side_anchor = MeshletInstanceGpu::from_instance(
            &MeshInstance::dielectric([-2.8, 0.0, 0.0], 0.65, [0.2, 0.35, 0.9], 0.4),
            1.0,
            0.0,
        );

        let engine = MeshletGpuEngine::new(
            &device,
            &dag,
            &[occluder_in_front, center_target, side_anchor],
            320,
            180,
        )
        .expect("engine");
        let cam = Camera {
            eye: [0.0, 0.0, 6.5],
            target: [0.0, 0.0, -4.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 200.0,
        };
        let light = Light {
            direction: [0.0, 0.2, 1.0],
            color: [1.0, 1.0, 1.0],
            intensity: 3.0,
        };

        // Frame 0: initial frame with empty prior Hi-Z -> everything in frustum renders in Pass 1
        // and seeds Hi-Z with the large foreground occluder at z=2.0.
        let stats0 = engine
            .cull_and_render(&device, &queue, cam, light, 1.5, [0.0; 4])
            .expect("frame 0");
        assert!(stats0.pass1_visible() > 0, "{label}: frame 0 pass1 visible");
        assert_eq!(stats0.pass2_visible(), 0, "{label}: frame 0 pass2 must be 0");
        assert_eq!(stats0.occlusion_culled, 0, "{label}: frame 0 occlusion_culled must be 0");

        // Frame 1 (negative control): static scene; center_target remains hidden behind occluder.
        // Pass 1 pushes center_target to occluded_list; Pass 2 re-tests current Hi-Z and keeps it culled.
        let stats1 = engine
            .cull_and_render(&device, &queue, cam, light, 1.5, [0.0; 4])
            .expect("frame 1 static");
        assert!(
            stats1.pass1_occluded() > 0 && stats1.occlusion_culled > 0,
            "{label}: static occluder must keep target occlusion-culled: {stats1:?}"
        );
        assert_eq!(
            stats1.pass2_visible(),
            0,
            "{label}: static scene must not recover disoccluded clusters in pass 2: {stats1:?}"
        );
        assert_eq!(
            stats1.visible_meshlets,
            stats1.pass1_visible(),
            "{label}: static visible meshlets must equal pass1_visible"
        );

        // Frame 2 (disocclusion): move occluder far off-frustum while keeping side_anchor + center_target.
        // Pass 1 sees prior-frame Hi-Z blocking center_target -> pushes center_target to occluded_list,
        // renders side_anchor into current depth + Pass-1 Hi-Z, and Pass 2 recovers center_target!
        let occluder_moved_away = MeshletInstanceGpu::from_instance(
            &MeshInstance::dielectric([40.0, 0.0, 2.0], 3.2, [0.85, 0.2, 0.2], 0.4),
            1.0,
            0.0,
        );
        engine.update_instances(&queue, &[occluder_moved_away, center_target, side_anchor]);
        let stats2 = engine
            .cull_and_render(&device, &queue, cam, light, 1.5, [0.0; 4])
            .expect("frame 2 disocclusion");
        assert!(
            stats2.pass1_visible() > 0,
            "{label}: unoccluded side_anchor must render in Pass 1: {stats2:?}"
        );
        assert!(
            stats2.pass1_occluded() > 0 && stats2.pass2_visible() > 0,
            "{label}: newly disoccluded center_target must be queued in Pass 1 and recovered in Pass 2: {stats2:?}"
        );
        assert_eq!(
            stats2.visible_meshlets,
            stats2.pass1_visible() + stats2.pass2_visible(),
            "{label}: Pass-1 survivors and Pass-2 disoccluded draws must be disjoint (no double-draw): {stats2:?}"
        );
        assert_eq!(
            stats2.occlusion_culled, 0,
            "{label}: once occluder leaves, no clusters remain occluded after Pass 2: {stats2:?}"
        );

        let rgba = engine.capture_rgba(&device, &queue).expect("capture frame 2");
        let center = (90 * 320 + 160) * 4;
        assert!(
            rgba[center + 1] > 45 && rgba[center + 1] > rgba[center] + 15,
            "{label}: Pass-2 disoccluded green center target must rasterize to framebuffer, got {:?}",
            &rgba[center..center + 4]
        );
    }

    #[test]
    fn gpu_meshlet_2pass_hiz_disocclusion_recovers_without_double_draw_dx12_and_vulkan() {
        run_meshlet_2pass_hiz_disocclusion(wgpu::Backends::DX12, "DX12");
        run_meshlet_2pass_hiz_disocclusion(wgpu::Backends::VULKAN, "Vulkan");
    }

    #[test]
    fn meshlet_page_streamer_lru_budget_and_apak_roundtrip() {
        let mut dag = MeshletDag {
            vertices: Vec::new(),
            indices: Vec::new(),
            meshlets: Vec::new(),
            lod_levels: 2,
            lod0_triangles: 400,
            lod0_meshlets: 400,
        };
        for i in 0..400u32 {
            dag.meshlets.push(MeshletGpu {
                sphere: [(i % 20) as f32, 0.0, (i / 20) as f32, 0.5],
                parent_sphere: [(i % 20) as f32, 0.0, (i / 20) as f32, 1.0],
                cone: [0.0, 1.0, 0.0, 1.0],
                error_lod: [0.05 + (i % 4) as f32 * 0.02, 0.25, (i % 2) as f32, 0.0],
                draw_info: [i * 3, 3, 0, 1],
            });
        }
        let pages = MeshletPageStreamer::cook_meshlet_pages(&dag);
        assert!(pages.len() >= 2, "expected multiple 64KB cluster pages");
        let blob = MeshletPageStreamer::serialize_pages(&pages);
        let decoded = MeshletPageStreamer::deserialize_pages(&blob).expect("decode AMLP");
        assert_eq!(decoded.len(), pages.len());
        assert_eq!(decoded[0].header, pages[0].header);

        let single_page_bytes = u64::from(pages[0].header.payload_bytes);
        let mut streamer = MeshletPageStreamer::new(single_page_bytes + 64);
        streamer.register_pages(&decoded);
        let st = streamer.stream_frame([0.0, 2.0, 0.0], 55.0, 1080, 0.1);
        assert!(st.resident_bytes <= st.budget_bytes);
        assert!(
            st.evictions_total >= 1,
            "tight VRAM budget must evict LRU pages: {st:?}"
        );
        assert!(st.active_lod_clusters > 0);
    }
}
