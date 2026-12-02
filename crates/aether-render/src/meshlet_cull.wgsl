// Aether MicroMesh — GPU Compute Virtualized Meshlet DAG Culling & Indirect Draw Compaction
// Performs: (1) Nanite-style continuous DAG LOD cut, (2) 6-plane frustum culling,
// (3) backface normal-cone culling, (4) Hi-Z previous-frame depth-pyramid occlusion culling,
// and (5) atomic DrawIndexedIndirect compaction (single-material OR multi-material group mode).

struct CullUniforms {
    view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    frustum_planes: array<vec4<f32>, 6>,
    camera_pos_fov_scale: vec4<f32>,   // xyz = camera_pos, w = proj_scale (0.5 * height / tan(fovy/2))
    params: vec4<f32>,                 // x = pixel_error_threshold, y = znear, z = enable_cone_cull, w = enable_frustum_cull
    hiz_params: vec4<f32>,             // x = enable_hiz, y = hiz_width, z = hiz_height, w = hiz_max_mip
    counts: vec4<u32>,                 // x = meshlet_count, y = instance_count, z = max_draws, w = group_stride (0 = instanced mode, >0 = multi-material Renderer mode)
};

struct MeshletGpu {
    // xyz = local bounding sphere center, w = local bounding sphere radius
    sphere: vec4<f32>,
    // xyz = parent enclosing sphere center, w = parent sphere radius
    parent_sphere: vec4<f32>,
    // xyz = normal cone axis (unit), w = cone cutoff (sin(half_angle) or >= 1.0 if disabled)
    cone: vec4<f32>,
    // x = self_error, y = parent_error (>= 1e20 for root LOD), z = lod_level, w = owner_instance_idx (multi-material mode)
    error_lod: vec4<f32>,
    // x = first_index, y = index_count, z = base_vertex, w = triangle_count
    draw_info: vec4<u32>,
};

struct MeshletInstanceGpu {
    model0: vec4<f32>,
    model1: vec4<f32>,
    model2: vec4<f32>,
    model3: vec4<f32>,
    albedo_metallic: vec4<f32>,
    roughness_scale: vec4<f32>, // x = roughness, y = uniform_scale, z = lod_bias, w = foliage_wind_weight OR material_group_idx
};

// Matches wgpu DrawIndexedIndirectArgs (5 x u32 = 20 bytes)
struct DrawIndexedIndirect {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
};

struct CullStats {
    visible_meshlets: atomic<u32>,
    visible_triangles: atomic<u32>,
    frustum_culled: atomic<u32>,
    cone_culled: atomic<u32>,
    lod_culled: atomic<u32>,
    total_tested: atomic<u32>,
    lod0_drawn: atomic<u32>,
    lod_coarse_drawn: atomic<u32>,
    occlusion_culled: atomic<u32>,
    pad0: u32,
    pad1: u32,
    pad2: u32,
};

@group(0) @binding(0) var<uniform> cull: CullUniforms;
@group(0) @binding(1) var<storage, read> meshlets: array<MeshletGpu>;
@group(0) @binding(2) var<storage, read> instances: array<MeshletInstanceGpu>;
@group(0) @binding(3) var<storage, read_write> indirect_args: array<DrawIndexedIndirect>;
@group(0) @binding(4) var<storage, read_write> visible_instances: array<u32>;
@group(0) @binding(5) var<storage, read_write> stats: CullStats;
@group(0) @binding(6) var hiz_tex: texture_2d<f32>;
@group(0) @binding(7) var<storage, read_write> group_counts: array<atomic<u32>>;

fn project_error(error: f32, sphere_center: vec3<f32>, sphere_radius: f32, cam_pos: vec3<f32>, proj_scale: f32, znear: f32) -> f32 {
    if error >= 1.0e18 {
        return 1.0e18;
    }
    if error <= 0.0 {
        return 0.0;
    }
    let dist = max(length(sphere_center - cam_pos) - sphere_radius, znear);
    return (error * proj_scale) / dist;
}

fn transform_point(inst: MeshletInstanceGpu, p: vec3<f32>) -> vec3<f32> {
    let m = mat4x4<f32>(inst.model0, inst.model1, inst.model2, inst.model3);
    return (m * vec4<f32>(p, 1.0)).xyz;
}

fn transform_dir_unit(inst: MeshletInstanceGpu, d: vec3<f32>) -> vec3<f32> {
    let m = mat4x4<f32>(inst.model0, inst.model1, inst.model2, inst.model3);
    let td = (m * vec4<f32>(d, 0.0)).xyz;
    let l2 = dot(td, td);
    return select(d, td * inverseSqrt(l2), l2 > 1.0e-10);
}

// Conservative Hi-Z previous-frame depth-pyramid occlusion test.
// Projects the 8 corners of the bounding cube [c - r, c + r] through prev_view_proj,
// samples the conservative max depth at the enclosing mip level, and returns true iff
// the cluster is strictly farther than the farthest occluder in its screen-space footprint.
fn is_hiz_occluded(world_center: vec3<f32>, world_radius: f32) -> bool {
    var min_uv = vec2<f32>(1.0e9, 1.0e9);
    var max_uv = vec2<f32>(-1.0e9, -1.0e9);
    var min_z = 1.0;

    for (var cx = 0u; cx < 2u; cx += 1u) {
        let ox = select(-world_radius, world_radius, cx == 1u);
        for (var cy = 0u; cy < 2u; cy += 1u) {
            let oy = select(-world_radius, world_radius, cy == 1u);
            for (var cz = 0u; cz < 2u; cz += 1u) {
                let oz = select(-world_radius, world_radius, cz == 1u);
                let corner = world_center + vec3<f32>(ox, oy, oz);
                let clip = cull.prev_view_proj * vec4<f32>(corner, 1.0);
                // If any corner crosses or sits behind the near plane, conservatively keep visible.
                if clip.w <= 0.02 {
                    return false;
                }
                let ndc = clip.xyz / clip.w;
                let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
                min_uv = min(min_uv, uv);
                max_uv = max(max_uv, uv);
                min_z = min(min_z, ndc.z);
            }
        }
    }

    // Outside previous frame viewport or behind near plane: conservatively keep visible.
    if max_uv.x <= 0.0 || min_uv.x >= 1.0 || max_uv.y <= 0.0 || min_uv.y >= 1.0 || min_z <= 0.0 {
        return false;
    }

    let c_min = clamp(min_uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let c_max = clamp(max_uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let span_px = (c_max - c_min) * cull.hiz_params.yz;
    let max_dim = max(span_px.x, span_px.y);
    let max_mip = u32(max(cull.hiz_params.w, 0.0));
    let mip = min(u32(ceil(log2(max(max_dim, 1.0)))), max_mip);

    let mip_dims = vec2<i32>(textureDimensions(hiz_tex, i32(mip)));
    let mip_max = max(mip_dims - vec2<i32>(1, 1), vec2<i32>(0, 0));
    let p0 = clamp(vec2<i32>(c_min * vec2<f32>(mip_dims)), vec2<i32>(0, 0), mip_max);
    let p1 = clamp(vec2<i32>(c_max * vec2<f32>(mip_dims)), vec2<i32>(0, 0), mip_max);

    let z00 = textureLoad(hiz_tex, vec2<i32>(p0.x, p0.y), i32(mip)).r;
    let z10 = textureLoad(hiz_tex, vec2<i32>(p1.x, p0.y), i32(mip)).r;
    let z01 = textureLoad(hiz_tex, vec2<i32>(p0.x, p1.y), i32(mip)).r;
    let z11 = textureLoad(hiz_tex, vec2<i32>(p1.x, p1.y), i32(mip)).r;
    let max_occ_z = max(max(z00, z10), max(z01, z11));

    return min_z > max_occ_z + 0.0005;
}

@compute @workgroup_size(64, 1, 1)
fn cs_cull(@builtin(global_invocation_id) gid: vec3<u32>) {
    let group_stride = cull.counts.w;
    let multi_mat = group_stride > 0u;
    let meshlet_count = cull.counts.x;
    let total_jobs = select(meshlet_count * cull.counts.y, meshlet_count, multi_mat);
    let idx = gid.x;
    if idx >= total_jobs {
        return;
    }

    var inst_idx = 0u;
    var meshlet_idx = 0u;
    if multi_mat {
        meshlet_idx = idx;
        inst_idx = u32(meshlets[meshlet_idx].error_lod.w + 0.5);
        if inst_idx >= cull.counts.y {
            return;
        }
    } else {
        inst_idx = idx / meshlet_count;
        meshlet_idx = idx - inst_idx * meshlet_count;
    }

    atomicAdd(&stats.total_tested, 1u);

    let m = meshlets[meshlet_idx];
    let inst = instances[inst_idx];
    let scale = max(abs(inst.roughness_scale.y), 1.0e-4);
    let cam = cull.camera_pos_fov_scale.xyz;
    let proj_scale = cull.camera_pos_fov_scale.w;
    let threshold = max(cull.params.x * max(inst.roughness_scale.z, 0.1), 0.05);
    let znear = max(cull.params.y, 0.01);

    // 1. Continuous Nanite-style DAG Cluster LOD Cut (pop-free monotonic cut).
    // A cluster renders iff its own projected error <= threshold AND its parent's projected error > threshold.
    let world_center = transform_point(inst, m.sphere.xyz);
    let world_radius = m.sphere.w * scale;
    let parent_world_center = transform_point(inst, m.parent_sphere.xyz);
    let parent_world_radius = m.parent_sphere.w * scale;

    let self_proj = project_error(m.error_lod.x * scale, world_center, world_radius, cam, proj_scale, znear);
    let parent_proj = project_error(m.error_lod.y * scale, parent_world_center, parent_world_radius, cam, proj_scale, znear);
    if !(self_proj <= threshold && parent_proj > threshold) {
        atomicAdd(&stats.lod_culled, 1u);
        return;
    }

    // 2. 6-Plane Frustum Sphere Culling.
    if cull.params.w > 0.5 {
        for (var p = 0u; p < 6u; p += 1u) {
            let plane = cull.frustum_planes[p];
            if dot(plane.xyz, world_center) + plane.w < -world_radius {
                atomicAdd(&stats.frustum_culled, 1u);
                return;
            }
        }
    }

    // 3. Normal-Cone Backface Culling (conservatively checks against sphere radius).
    if cull.params.z > 0.5 && m.cone.w < 0.99 {
        let to_center = world_center - cam;
        let dist = length(to_center);
        if dist > world_radius + 0.05 {
            let cone_axis = transform_dir_unit(inst, m.cone.xyz);
            if dot(to_center, cone_axis) >= m.cone.w * dist + world_radius {
                atomicAdd(&stats.cone_culled, 1u);
                return;
            }
        }
    }

    // 4. Hi-Z Previous-Frame Depth-Pyramid Occlusion Culling.
    if cull.hiz_params.x > 0.5 {
        if is_hiz_occluded(world_center, world_radius) {
            atomicAdd(&stats.occlusion_culled, 1u);
            return;
        }
    }

    // 5. Compact visible cluster into indirect draw buffer.
    let slot = atomicAdd(&stats.visible_meshlets, 1u);
    atomicAdd(&stats.visible_triangles, m.draw_info.w);
    if m.error_lod.z < 0.5 {
        atomicAdd(&stats.lod0_drawn, 1u);
    } else {
        atomicAdd(&stats.lod_coarse_drawn, 1u);
    }

    if multi_mat {
        let mat_group = u32(inst.roughness_scale.w + 0.5);
        let gslot = atomicAdd(&group_counts[mat_group], 1u);
        if gslot < group_stride {
            let out_idx = mat_group * group_stride + gslot;
            indirect_args[out_idx] = DrawIndexedIndirect(
                m.draw_info.y,
                1u,
                m.draw_info.x,
                i32(m.draw_info.z),
                inst_idx,
            );
        }
    } else if slot < cull.counts.z {
        indirect_args[slot] = DrawIndexedIndirect(
            m.draw_info.y,
            1u,
            m.draw_info.x,
            i32(m.draw_info.z),
            slot,
        );
        visible_instances[slot] = inst_idx;
    }
}
