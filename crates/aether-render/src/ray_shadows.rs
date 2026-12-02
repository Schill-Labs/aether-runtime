use crate::{pbr::DrawVertex, rt::instance_affine, IndexedGeometry, MeshInstance, MAX_INSTANCES};
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct BounceMaterial {
    /// Effective linear albedo RGB + metallic (w) for 1-bounce RT GI and hit-shaded reflections.
    pub albedo_metallic: [f32; 4],
    /// Linear emissive radiance RGB + roughness (w).
    pub emissive_roughness: [f32; 4],
}

impl Default for BounceMaterial {
    fn default() -> Self {
        Self {
            albedo_metallic: [0.5, 0.5, 0.5, 0.0],
            emissive_roughness: [0.0, 0.0, 0.0, 0.5],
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
fn skylight_gi_radiance(position: vec3f, geometric: vec3f, normal: vec3f, screen_xy: vec2f) -> vec3f {
    return vec3f(0.0);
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
};

@group(3) @binding(0) var occluders: acceleration_structure;
@group(3) @binding(1) var<storage, read> bounce_materials: array<BounceMaterial>;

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

fn shade_bounce_hit(instance_id: u32, hit_t: f32) -> vec3f {
    let count = arrayLength(&bounce_materials);
    if instance_id >= count {
        return vec3f(0.0);
    }
    let mat = bounce_materials[instance_id];
    let albedo = mat.albedo_metallic.rgb;
    let metallic = mat.albedo_metallic.w;
    let emissive = mat.emissive_roughness.rgb;
    let sky_avg = select(
        0.5 * (frame.ibl_sky.xyz + frame.ibl_ground.xyz),
        textureSampleLevel(environment_diffuse, environment_sampler, vec3f(0.0, 1.0, 0.0), 0.0).rgb,
        frame.environment.w != 0.0,
    );
    let direct_avg = frame.light_color.xyz * frame.light_dir.w * 0.25;
    let diffuse_bounce = albedo * (1.0 - metallic) * (sky_avg * 0.65 + direct_avg);
    let falloff = 1.0 / (1.0 + 0.04 * hit_t * hit_t);
    return (diffuse_bounce + emissive * 1.35) * falloff;
}

fn ign_phase(screen_xy: vec2f, frame_index: f32) -> f32 {
    if frame_index == 0.0 {
        return 0.0;
    }
    let p = screen_xy + vec2f(5.588238 * frame_index, 7.123456 * frame_index);
    return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715))));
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
// A cosine-distributed hemisphere puts more rays near the diffuse lobe; when TAA is active,
// screen-space IGN + per-frame golden rotation lets 4-8 rays/frame converge cleanly.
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

// Full 1-bounce hardware ray-traced diffuse GI: unoccluded rays sample HDR sky,
// occluded rays bounce hit-instance diffuse + emissive radiance.
fn skylight_gi_radiance(position: vec3f, geometric: vec3f, normal: vec3f, screen_xy: vec2f) -> vec3f {
    let count = u32(frame.rt_params.x);
    if count == 0u || frame.rt_params.w <= 0.5 {
        return vec3f(0.0);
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
    var bounce = vec3f(0.0);
    for (var i = 0u; i < count; i++) {
        let radial_sq = (f32(i) + radial_offset) / f32(count);
        let phi = f32(i) * 2.39996323 + phi_offset;
        let direction = sqrt(1.0 - radial_sq) * normal
            + sqrt(radial_sq) * (cos(phi) * tangent + sin(phi) * bitangent);
        var sky_sample: vec3f;
        if frame.environment.w != 0.0 {
            let lookup = panorama_direction(direction);
            sky_sample = textureSampleLevel(environment_reflection, environment_sampler, lookup, 0.0).rgb;
        } else {
            sky_sample = mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, direction.y * 0.5 + 0.5);
        }
        unoccluded += sky_sample;
        if dot(direction, geometric) > 0.0 {
            var ray: ray_query;
            rayQueryInitialize(&ray, occluders, RayDesc(0u, 0xffu, 0.001, 1e5, origin, direction));
            rayQueryProceed(&ray);
            let hit = rayQueryGetCommittedIntersection(&ray);
            if hit.kind == RAY_QUERY_INTERSECTION_NONE {
                visible += sky_sample;
            } else {
                bounce += shade_bounce_hit(hit.instance_custom_data, hit.t);
            }
        }
    }
    let sky_ratio = clamp((visible + vec3f(1.0e-6)) / (unoccluded + vec3f(1.0e-6)), vec3f(0.0), vec3f(1.0));
    let base_irradiance = select(
        mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, normal.y * 0.5 + 0.5),
        textureSampleLevel(environment_diffuse, environment_sampler, panorama_direction(normal), 0.0).rgb,
        frame.environment.w != 0.0,
    );
    return base_irradiance * sky_ratio + bounce / f32(count);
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

fn specular_hit_radiance(position: vec3f, geometric: vec3f, normal: vec3f, view: vec3f, roughness: f32, screen_xy: vec2f, env_spec: vec3f) -> vec3f {
    let count = u32(frame.rt_params.y);
    if count == 0u || frame.rt_params.w <= 0.5 {
        return env_spec;
    }
    let refl = reflect(-view, normal);
    if dot(refl, geometric) <= 0.0 {
        return vec3f(0.0);
    }
    let origin = position + 0.01 * geometric;
    let spread = roughness * roughness * 0.5;
    let axis = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(refl.y) > 0.9);
    let tangent = normalize(cross(axis, refl));
    let bitangent = cross(refl, tangent);
    let phase = ign_phase(screen_xy + vec2f(17.0, 31.0), frame.rt_params.z);
    let radial_offset = select(0.5, fract(phase + 0.5), frame.rt_params.z != 0.0);
    let phi_offset = phase * 6.2831853;
    var accum = vec3f(0.0);
    for (var i = 0u; i < count; i++) {
        let u = (f32(i) + radial_offset) / f32(count);
        let angle = f32(i) * 2.39996323 + phi_offset;
        let cone = sqrt(u) * spread;
        let dir = select(
            normalize(refl + cone * (cos(angle) * tangent + sin(angle) * bitangent)),
            refl,
            count == 1u && spread < 0.01,
        );
        if dot(dir, geometric) > 0.0 {
            var ray: ray_query;
            rayQueryInitialize(&ray, occluders, RayDesc(0u, 0xffu, 0.001, 1e5, origin, dir));
            rayQueryProceed(&ray);
            let hit = rayQueryGetCommittedIntersection(&ray);
            if hit.kind == RAY_QUERY_INTERSECTION_NONE {
                accum += env_spec;
            } else {
                accum += shade_bounce_hit(hit.instance_custom_data, hit.t);
            }
        }
    }
    return accum / f32(count);
}

";

pub(crate) struct RayShadows {
    pub layout: wgpu::BindGroupLayout,
    pub bind_group: wgpu::BindGroup,
    tlas: wgpu::Tlas,
    materials_buf: wgpu::Buffer,
    meshes: Vec<wgpu::Blas>,
    mesh_albedos: Vec<[f32; 3]>,
    mesh_emissions: Vec<[f32; 3]>,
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
        let tlas = create_tlas(device, 1);
        let bind_group = bind_tlas(device, &layout, &tlas, &materials_buf);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.build_acceleration_structures([], [&tlas]);
        queue.submit([encoder.finish()]);
        Self {
            layout,
            bind_group,
            tlas,
            materials_buf,
            meshes: Vec::new(),
            mesh_albedos: Vec::new(),
            mesh_emissions: Vec::new(),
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
    ) {
        let mut encoder = device.create_command_encoder(&Default::default());
        self.meshes.clear();
        let count = geometry.map_or(0, |geometry| geometry.draws.len() as u32);
        self.tlas = create_tlas(device, count.max(1));
        self.bind_group = bind_tlas(device, &self.layout, &self.tlas, &self.materials_buf);
        self.transforms.clear();
        self.mesh_albedos = albedos;
        self.mesh_emissions = emissions;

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
                    BounceMaterial {
                        albedo_metallic: [
                            inst.albedo[0] * tex_alb[0],
                            inst.albedo[1] * tex_alb[1],
                            inst.albedo[2] * tex_alb[2],
                            inst.metallic,
                        ],
                        emissive_roughness: [em[0], em[1], em[2], inst.roughness],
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
        ],
    })
}
