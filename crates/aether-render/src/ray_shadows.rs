use crate::{pbr::DrawVertex, rt::instance_affine, IndexedGeometry, MeshInstance, MAX_INSTANCES};
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct BounceMaterial {
    /// Effective linear albedo RGB + metallic (w) for per-instance RT fallback.
    pub albedo_metallic: [f32; 4],
    /// Linear emissive radiance RGB + roughness (w).
    pub emissive_roughness: [f32; 4],
    /// x = first triangle index in `bounce_triangles`, y = triangle count, zw = reserved.
    pub meta: [u32; 4],
}

impl Default for BounceMaterial {
    fn default() -> Self {
        Self {
            albedo_metallic: [0.5, 0.5, 0.5, 0.0],
            emissive_roughness: [0.0, 0.0, 0.0, 0.5],
            meta: [0, 0, 0, 0],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct BounceTriangle {
    /// Centroid-sampled linear albedo RGB + metallic (w).
    pub albedo_metallic: [f32; 4],
    /// Centroid-sampled linear emissive RGB + roughness (w).
    pub emissive_roughness: [f32; 4],
    /// Geometric triangle unit normal xyz + pad.
    pub normal_pad: [f32; 4],
}

impl Default for BounceTriangle {
    fn default() -> Self {
        Self {
            albedo_metallic: [0.5, 0.5, 0.5, 0.0],
            emissive_roughness: [0.0, 0.0, 0.0, 0.5],
            normal_pad: [0.0, 1.0, 0.0, 0.0],
        }
    }
}

pub(crate) const SUN_VISIBILITY: &str = "
fn sun_visibility(position: vec3<f32>, normal: vec3<f32>, light: vec3<f32>) -> f32 {
    return 1.0;
}
fn point_visibility(origin: vec3<f32>, direction: vec3<f32>, max_dist: f32) -> f32 {
    return 1.0;
}
fn skylight_visibility(position: vec3f, geometric: vec3f, normal: vec3f, screen_xy: vec2f) -> vec3f {
    return vec3f(1.0);
}
fn skylight_gi_radiance(position: vec3f, geometric: vec3f, normal: vec3f, screen_xy: vec2f, base_irradiance: vec3f) -> vec3f {
    return base_irradiance;
}
fn specular_visibility(position: vec3f, geometric: vec3f, normal: vec3f, view: vec3f, roughness: f32, screen_xy: vec2f) -> f32 {
    return 1.0;
}
fn specular_hit_radiance(position: vec3f, geometric: vec3f, normal: vec3f, view: vec3f, roughness: f32, screen_xy: vec2f, env_spec: vec3f) -> vec3f {
    return env_spec;
}

";

pub(crate) const TRACED_SUN_VISIBILITY: &str = "
struct BounceMaterial {
    albedo_metallic: vec4<f32>,
    emissive_roughness: vec4<f32>,
    tri_info: vec4<u32>,
};

struct BounceTriangle {
    albedo_metallic: vec4<f32>,
    emissive_roughness: vec4<f32>,
    normal_pad: vec4<f32>,
};

@group(3) @binding(0) var occluders: acceleration_structure;
@group(3) @binding(1) var<storage, read> bounce_materials: array<BounceMaterial>;
@group(3) @binding(2) var<storage, read> bounce_triangles: array<BounceTriangle>;

fn trace_visibility(origin: vec3<f32>, direction: vec3<f32>) -> f32 {
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(4u, 0xffu, 0.001, 1e5, origin, direction));
    rayQueryProceed(&ray);
    return select(0.0, 1.0, rayQueryGetCommittedIntersection(&ray).kind == RAY_QUERY_INTERSECTION_NONE);
}

fn point_visibility(origin: vec3<f32>, direction: vec3<f32>, max_dist: f32) -> f32 {
    let t_max = max(max_dist - 0.02, 0.01);
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(4u, 0xffu, 0.01, t_max, origin, direction));
    rayQueryProceed(&ray);
    return select(0.0, 1.0, rayQueryGetCommittedIntersection(&ray).kind == RAY_QUERY_INTERSECTION_NONE);
}

fn ign_phase(screen_xy: vec2f, frame_index: f32) -> f32 {
    if frame_index == 0.0 {
        return 0.0;
    }
    let p = screen_xy + vec2f(5.588238 * frame_index, 7.123456 * frame_index);
    return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715))));
}

// Per-triangle textured 2-bounce physical radiance at a ray-query hit point.
// Radiance is invariant along vacuum rays (no non-physical distance falloff).
fn shade_bounce_hit(
    instance_id: u32,
    primitive_index: u32,
    hit_pos: vec3f,
    ray_dir: vec3f,
    phase: f32,
) -> vec3f {
    let mat_count = arrayLength(&bounce_materials);
    if instance_id >= mat_count {
        return vec3f(0.0);
    }
    let mat = bounce_materials[instance_id];
    var albedo = mat.albedo_metallic.rgb;
    var metallic = mat.albedo_metallic.w;
    var emissive = mat.emissive_roughness.rgb;
    var hit_n = normalize(-ray_dir);

    let tri_total = arrayLength(&bounce_triangles);
    if primitive_index < mat.tri_info.y {
        let tri_idx = mat.tri_info.x + primitive_index;
        if tri_idx < tri_total {
            let tri = bounce_triangles[tri_idx];
            albedo = tri.albedo_metallic.rgb * mat.albedo_metallic.rgb;
            metallic = clamp(tri.albedo_metallic.w, 0.0, 1.0);
            emissive = tri.emissive_roughness.rgb;
            let raw_n = tri.normal_pad.xyz;
            if dot(raw_n, raw_n) > 1.0e-6 {
                let un = normalize(raw_n);
                hit_n = select(un, -un, dot(un, ray_dir) > 0.0);
            }
        }
    }

    // 2nd-bounce hemisphere sky visibility probe from the hit point.
    let axis2 = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(hit_n.y) > 0.9);
    let t2 = normalize(cross(axis2, hit_n));
    let b2 = cross(hit_n, t2);
    let r2_sq = fract(phase * 1.6180339 + 0.37);
    let phi2 = phase * 6.2831853 + 2.39996323;
    let dir2 = sqrt(1.0 - r2_sq) * hit_n + sqrt(r2_sq) * (cos(phi2) * t2 + sin(phi2) * b2);
    let sky_vis2 = trace_visibility(hit_pos + 0.015 * hit_n, dir2);

    let sky_irrad = select(
        mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, hit_n.y * 0.5 + 0.5),
        textureSampleLevel(environment_diffuse, environment_sampler, panorama_direction(hit_n), 0.0).rgb,
        frame.environment.w != 0.0,
    );
    var direct_hit = vec3f(0.0);
    if frame.light_dir.w > 0.0 {
        let l = normalize(frame.light_dir.xyz);
        let ndotl = max(dot(hit_n, l), 0.0);
        if ndotl > 0.0 {
            let sun_vis = trace_visibility(hit_pos + 0.015 * hit_n, l);
            direct_hit = (frame.light_color.xyz * frame.light_dir.w / PI) * ndotl * sun_vis;
        }
    }
    let inv_ibl = 1.0 / max(frame.ibl_sky.w, 1.0e-4);
    let diffuse_bounce = albedo * (1.0 - metallic) * (sky_irrad * mix(0.25, 1.0, sky_vis2) + direct_hit * inv_ibl);
    return diffuse_bounce + emissive * inv_ibl;
}

fn sun_visibility(position: vec3<f32>, normal: vec3<f32>, light: vec3<f32>) -> f32 {
    if dot(normal, light) <= 0.0 {
        return 0.0;
    }
    let origin = position + 0.01 * normal;
    let half_sin_sq = frame.light_color.w;
    if half_sin_sq == 0.0 {
        return trace_visibility(origin, light);
    }
    let axis = select(vec3f(0, 1, 0), vec3f(1, 0, 0), abs(light.y) > 0.9);
    let tangent = normalize(cross(axis, light));
    let bitangent = cross(light, tangent);
    var visible = 0.0;
    for (var i = 0u; i < 16u; i++) {
        // Equal-solid-angle strata over the emitter disk, stable across frames.
        let h = (f32(i) + 0.5) / 16.0 * half_sin_sq;
        let phi = f32(i) * 2.39996323;
        let radial = 2.0 * sqrt(h * (1.0 - h));
        let direction = (1.0 - 2.0 * h) * light + radial * (cos(phi) * tangent + sin(phi) * bitangent);
        visible += trace_visibility(origin, direction);
    }
    return visible / 16.0;
}

// Estimate incident sky visibility relative to the unoccluded irradiance cube.
// Strictly monotonic <= 1.0 when rt_gi == false.
fn skylight_visibility(position: vec3f, geometric: vec3f, normal: vec3f, screen_xy: vec2f) -> vec3f {
    let count = u32(frame.rt_params.x);
    if count == 0u || frame.rt_params.w > 0.5 {
        return vec3f(1.0);
    }
    let axis = select(vec3f(0, 1, 0), vec3f(1, 0, 0), abs(normal.y) > 0.9);
    let tangent = normalize(cross(axis, normal));
    let bitangent = cross(normal, tangent);
    let origin = position + 0.01 * geometric;
    let phase = ign_phase(screen_xy, frame.rt_params.z);
    let radial_offset = select(0.5, fract(phase + 0.5), frame.rt_params.z != 0.0);
    let phi_offset = phase * 6.2831853;
    var unoccluded = vec3f(0.0);
    var visible = vec3f(0.0);
    for (var i = 0u; i < count; i++) {
        let radial_sq = (f32(i) + radial_offset) / f32(count);
        let phi = f32(i) * 2.39996323 + phi_offset;
        let direction = sqrt(1.0 - radial_sq) * normal
            + sqrt(radial_sq) * (cos(phi) * tangent + sin(phi) * bitangent);
        var sample: vec3f;
        if frame.environment.w != 0.0 {
            let lookup = panorama_direction(direction);
            sample = textureSampleLevel(environment_reflection, environment_sampler, lookup, 0.0).rgb;
        } else {
            sample = mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, direction.y * 0.5 + 0.5);
        }
        unoccluded += sample;
        if dot(direction, geometric) > 0.0 {
            visible += sample * trace_visibility(origin, direction);
        }
    }
    return clamp((visible + vec3f(1.0e-6)) / (unoccluded + vec3f(1.0e-6)), vec3f(0.0), vec3f(1.0));
}

// Physically-based cosine-weighted 2-bounce hardware ray-traced diffuse GI:
// Uses a ratio control variate against prefiltered irradiance for zero-variance unoccluded sky,
// plus exact per-triangle textured 2-bounce radiance on occluded rays.
fn skylight_gi_radiance(position: vec3f, geometric: vec3f, normal: vec3f, screen_xy: vec2f, base_irradiance: vec3f) -> vec3f {
    let count = u32(frame.rt_params.x);
    if count == 0u || frame.rt_params.w <= 0.5 {
        return base_irradiance;
    }
    let axis = select(vec3f(0, 1, 0), vec3f(1, 0, 0), abs(normal.y) > 0.9);
    let tangent = normalize(cross(axis, normal));
    let bitangent = cross(normal, tangent);
    let origin = position + 0.006 * geometric;
    let phase = ign_phase(screen_xy, frame.rt_params.z);
    let radial_offset = select(0.5, fract(phase + 0.5), frame.rt_params.z != 0.0);
    let phi_offset = phase * 6.2831853;
    var unoccluded_sky = vec3f(0.0);
    var visible_sky = vec3f(0.0);
    var bounce_accum = vec3f(0.0);
    let sample_mip = clamp(3.5 - 0.5 * log2(f32(count)), 1.0, 3.0);
    for (var i = 0u; i < count; i++) {
        let radial_sq = (f32(i) + radial_offset) / f32(count);
        let phi = f32(i) * 2.39996323 + phi_offset;
        let direction = sqrt(1.0 - radial_sq) * normal
            + sqrt(radial_sq) * (cos(phi) * tangent + sin(phi) * bitangent);
        var sky_sample: vec3f;
        if frame.environment.w != 0.0 {
            let lookup = panorama_direction(direction);
            sky_sample = textureSampleLevel(environment_reflection, environment_sampler, lookup, sample_mip).rgb;
        } else {
            sky_sample = mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, direction.y * 0.5 + 0.5);
        }
        unoccluded_sky += sky_sample;
        if dot(direction, geometric) > 0.0 {
            var ray: ray_query;
            rayQueryInitialize(&ray, occluders, RayDesc(0u, 0xffu, 0.001, 1e5, origin, direction));
            rayQueryProceed(&ray);
            let hit = rayQueryGetCommittedIntersection(&ray);
            if hit.kind == RAY_QUERY_INTERSECTION_NONE {
                visible_sky += sky_sample;
            } else {
                let hit_pos = origin + direction * hit.t;
                bounce_accum += shade_bounce_hit(
                    hit.instance_custom_data,
                    hit.primitive_index,
                    hit_pos,
                    direction,
                    fract(phase + f32(i) * 0.381966),
                );
            }
        }
    }
    let sky_ratio = clamp((visible_sky + vec3f(1.0e-6)) / (unoccluded_sky + vec3f(1.0e-6)), vec3f(0.0), vec3f(1.0));
    return base_irradiance * sky_ratio + bounce_accum / f32(count);
}

fn specular_visibility(position: vec3f, geometric: vec3f, normal: vec3f, view: vec3f, roughness: f32, screen_xy: vec2f) -> f32 {
    let count = u32(frame.rt_params.y);
    if count == 0u || frame.rt_params.w > 0.5 {
        return 1.0;
    }
    let refl = reflect(-view, normal);
    if dot(refl, geometric) <= 0.0 {
        return 0.0;
    }
    let origin = position + 0.01 * geometric;
    let spread = roughness * roughness * 0.5;
    if count == 1u && spread < 0.01 {
        return trace_visibility(origin, refl);
    }
    let axis = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(refl.y) > 0.9);
    let tangent = normalize(cross(axis, refl));
    let bitangent = cross(refl, tangent);
    let phase = ign_phase(screen_xy + vec2f(17.0, 31.0), frame.rt_params.z);
    let radial_offset = select(0.5, fract(phase + 0.5), frame.rt_params.z != 0.0);
    let phi_offset = phase * 6.2831853;
    var visible = 0.0;
    for (var i = 0u; i < count; i++) {
        let u = (f32(i) + radial_offset) / f32(count);
        let angle = f32(i) * 2.39996323 + phi_offset;
        let cone = sqrt(u) * spread;
        let dir = normalize(refl + cone * (cos(angle) * tangent + sin(angle) * bitangent));
        if dot(dir, geometric) > 0.0 {
            visible += trace_visibility(origin, dir);
        }
    }
    return visible / f32(count);
}

// Heitz (2018) isotropic GGX Visible Normal Distribution Function (VNDF) importance sampler.
// Guarantees dot(v_local, h_local) > 0 with zero wasted back-facing microfacet samples.
fn sample_ggx_vndf(v_local: vec3f, alpha: f32, u1: f32, u2: f32) -> vec3f {
    let vh = normalize(vec3f(alpha * v_local.x, alpha * v_local.y, max(v_local.z, 1.0e-4)));
    let lensq = vh.x * vh.x + vh.y * vh.y;
    let t1 = select(vec3f(1.0, 0.0, 0.0), vec3f(-vh.y, vh.x, 0.0) * inverseSqrt(lensq), lensq > 1.0e-7);
    let t2 = cross(vh, t1);
    let r = sqrt(clamp(u1, 0.0, 0.9999));
    let phi = 6.2831853 * u2;
    let p1 = r * cos(phi);
    var p2 = r * sin(phi);
    let s = 0.5 * (1.0 + vh.z);
    p2 = (1.0 - s) * sqrt(max(1.0 - p1 * p1, 0.0)) + s * p2;
    let nh = p1 * t1 + p2 * t2 + sqrt(max(1.0 - p1 * p1 - p2 * p2, 0.0)) * vh;
    return normalize(vec3f(alpha * nh.x, alpha * nh.y, max(nh.z, 0.0)));
}

// Heitz 2018 GGX VNDF importance-sampled hardware ray-traced specular reflections with per-triangle hit shading.
fn specular_hit_radiance(position: vec3f, geometric: vec3f, normal: vec3f, view: vec3f, roughness: f32, screen_xy: vec2f, env_spec: vec3f) -> vec3f {
    let count = u32(frame.rt_params.y);
    if count == 0u || frame.rt_params.w <= 0.5 {
        return env_spec;
    }
    let origin = position + 0.006 * geometric;
    let a = max(roughness * roughness, 0.002);
    let axis = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(normal.y) > 0.9);
    let tangent = normalize(cross(axis, normal));
    let bitangent = cross(normal, tangent);
    let v_local = vec3f(dot(view, tangent), dot(view, bitangent), max(dot(view, normal), 1.0e-4));
    let phase = ign_phase(screen_xy + vec2f(17.0, 31.0), frame.rt_params.z);
    let radial_offset = select(0.5, fract(phase + 0.5), frame.rt_params.z != 0.0);
    let spec_mip = clamp(roughness * frame.environment.z * 0.65, 0.0, frame.environment.z);
    var accum = vec3f(0.0);
    var valid_w = 0.0;
    for (var i = 0u; i < count; i++) {
        let u1 = min((f32(i) + radial_offset) / f32(count), 0.96);
        let u2 = fract(f32(i) * 0.38196601 + phase);
        let h_local = sample_ggx_vndf(v_local, a, u1, u2);
        let half_v = normalize(h_local.x * tangent + h_local.y * bitangent + h_local.z * normal);
        let dir = reflect(-view, half_v);
        if dot(dir, geometric) > 0.0 {
            var ray: ray_query;
            rayQueryInitialize(&ray, occluders, RayDesc(0u, 0xffu, 0.001, 1e5, origin, dir));
            rayQueryProceed(&ray);
            let hit = rayQueryGetCommittedIntersection(&ray);
            if hit.kind == RAY_QUERY_INTERSECTION_NONE {
                if frame.environment.w != 0.0 {
                    let lookup = panorama_direction(dir);
                    accum += textureSampleLevel(environment_reflection, environment_sampler, lookup, spec_mip).rgb;
                } else {
                    accum += env_spec;
                }
            } else {
                let hit_pos = origin + dir * hit.t;
                accum += shade_bounce_hit(
                    hit.instance_custom_data,
                    hit.primitive_index,
                    hit_pos,
                    dir,
                    fract(phase + f32(i) * 0.6180339),
                );
            }
            valid_w += 1.0;
        }
    }
    return select(env_spec, accum / valid_w, valid_w > 0.0);
}

";

pub(crate) struct RayShadows {
    pub layout: wgpu::BindGroupLayout,
    pub bind_group: wgpu::BindGroup,
    tlas: wgpu::Tlas,
    materials_buf: wgpu::Buffer,
    triangles_buf: wgpu::Buffer,
    meshes: Vec<wgpu::Blas>,
    mesh_albedos: Vec<[f32; 3]>,
    mesh_emissions: Vec<[f32; 3]>,
    mesh_tri_ranges: Vec<(u32, u32)>,
    transforms: Vec<[f32; 12]>,
}

impl RayShadows {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-ray-shadow-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::AccelerationStructure {
                        vertex_return: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let materials_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-ray-bounce-materials"),
            size: u64::from(MAX_INSTANCES) * size_of::<BounceMaterial>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let default_mat = BounceMaterial::default();
        queue.write_buffer(&materials_buf, 0, bytemuck::bytes_of(&default_mat));
        let triangles_buf = create_triangles_buf(device, &[BounceTriangle::default()]);
        let tlas = create_tlas(device, 1);
        let bind_group = bind_tlas(device, &layout, &tlas, &materials_buf, &triangles_buf);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.build_acceleration_structures([], [&tlas]);
        queue.submit([encoder.finish()]);
        Self {
            layout,
            bind_group,
            tlas,
            materials_buf,
            triangles_buf,
            meshes: Vec::new(),
            mesh_albedos: Vec::new(),
            mesh_emissions: Vec::new(),
            mesh_tri_ranges: Vec::new(),
            transforms: Vec::new(),
        }
    }

    pub fn replace(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        geometry: Option<&IndexedGeometry>,
        albedos: Vec<[f32; 3]>,
        emissions: Vec<[f32; 3]>,
        triangles: Vec<BounceTriangle>,
        tri_ranges: Vec<(u32, u32)>,
    ) {
        let mut encoder = device.create_command_encoder(&Default::default());
        self.meshes.clear();
        let count = geometry.map_or(0, |geometry| geometry.draws.len() as u32);
        self.tlas = create_tlas(device, count.max(1));
        self.triangles_buf = if triangles.is_empty() {
            create_triangles_buf(device, &[BounceTriangle::default()])
        } else {
            create_triangles_buf(device, &triangles)
        };
        self.bind_group = bind_tlas(
            device,
            &self.layout,
            &self.tlas,
            &self.materials_buf,
            &self.triangles_buf,
        );
        self.transforms.clear();
        self.mesh_albedos = albedos;
        self.mesh_emissions = emissions;
        self.mesh_tri_ranges = tri_ranges;

        if let Some(geometry) = geometry {
            for draw in &geometry.draws {
                let size = wgpu::BlasTriangleGeometrySizeDescriptor {
                    vertex_format: wgpu::VertexFormat::Float32x3,
                    vertex_count: draw.vertices.len() as u32,
                    index_format: Some(wgpu::IndexFormat::Uint32),
                    index_count: Some(draw.indices.len() as u32),
                    flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
                };
                let blas = device.create_blas(
                    &wgpu::CreateBlasDescriptor {
                        label: Some("aether-ray-shadow-mesh"),
                        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                    },
                    wgpu::BlasGeometrySizeDescriptors::Triangles {
                        descriptors: vec![size.clone()],
                    },
                );
                encoder.build_acceleration_structures(
                    [&wgpu::BlasBuildEntry {
                        blas: &blas,
                        geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                            wgpu::BlasTriangleGeometry {
                                size: &size,
                                vertex_buffer: &geometry.vertices,
                                first_vertex: draw.vertices.start,
                                vertex_stride: std::mem::size_of::<DrawVertex>() as u64,
                                index_buffer: Some(&geometry.indices),
                                first_index: Some(draw.indices.start),
                                transform_buffer: None,
                                transform_buffer_offset: None,
                            },
                        ]),
                    }],
                    [],
                );
                self.meshes.push(blas);
            }
        }
        encoder.build_acceleration_structures([], [&self.tlas]);
        queue.submit([encoder.finish()]);
    }

    pub fn prepare(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        instances: &[MeshInstance],
    ) {
        let count = instances.len().min(self.meshes.len());
        if count > 0 {
            let bounce: Vec<BounceMaterial> = instances[..count]
                .iter()
                .enumerate()
                .map(|(i, inst)| {
                    let tex_alb = self.mesh_albedos.get(i).copied().unwrap_or([1.0; 3]);
                    let em = self.mesh_emissions.get(i).copied().unwrap_or([0.0; 3]);
                    let (tri_off, tri_cnt) = self.mesh_tri_ranges.get(i).copied().unwrap_or((0, 0));
                    BounceMaterial {
                        albedo_metallic: [
                            inst.albedo[0] * if tri_cnt > 0 { 1.0 } else { tex_alb[0] },
                            inst.albedo[1] * if tri_cnt > 0 { 1.0 } else { tex_alb[1] },
                            inst.albedo[2] * if tri_cnt > 0 { 1.0 } else { tex_alb[2] },
                            inst.metallic,
                        ],
                        emissive_roughness: [em[0], em[1], em[2], inst.roughness],
                        meta: [tri_off, tri_cnt, 0, 0],
                    }
                })
                .collect();
            queue.write_buffer(&self.materials_buf, 0, bytemuck::cast_slice(&bounce));
        }

        let transforms = instances
            .iter()
            .take(self.meshes.len())
            .map(instance_affine);
        if transforms.clone().eq(self.transforms.iter().copied()) {
            return;
        }
        self.transforms.clear();
        self.transforms.extend(transforms);
        for (index, blas) in self.meshes.iter().enumerate() {
            self.tlas[index] = self
                .transforms
                .get(index)
                .map(|&transform| wgpu::TlasInstance::new(blas, transform, index as u32, 0xff));
        }
        encoder.build_acceleration_structures([], [&self.tlas]);
    }
}

fn create_triangles_buf(device: &wgpu::Device, triangles: &[BounceTriangle]) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-ray-bounce-triangles"),
        contents: bytemuck::cast_slice(triangles),
        usage: wgpu::BufferUsages::STORAGE,
    })
}

fn create_tlas(device: &wgpu::Device, max_instances: u32) -> wgpu::Tlas {
    device.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("aether-ray-shadow-scene"),
        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        max_instances,
    })
}

fn bind_tlas(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    tlas: &wgpu::Tlas,
    materials_buf: &wgpu::Buffer,
    triangles_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-ray-shadow-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: tlas.as_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: materials_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: triangles_buf.as_entire_binding(),
            },
        ],
    })
}
