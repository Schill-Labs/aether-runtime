//! 160×90×128 Froxel Volumetric Fog Pass (zero `serde`).
//!
//! Regional fog extinction uses the exact same `sigma_t = ln(10) / visibility_m` formula as
//! `aether_core::weather_fronts::RegionalWeatherSim::visibility_between`, lit by directional sun,
//! moon, ambient storm tint, lightning flash, and up to 128 local point/spot lights (flashlight
//! cones visibly illuminate fog). Zero GPU cost when `froxel_enabled == false`.
//!
//! Note on region boundaries: the clear-air baseline (`base_visibility_m`) uses the camera's
//! current region `clear_visibility_m`, while active fronts are evaluated per froxel world
//! position. `RegionalWeatherSim::visibility_between` samples each ray point's own region
//! baseline; inside any region and across front boundaries they match, and only differ slightly
//! for clear-air rays crossing between two regions with different `clear_visibility_m` values.

use crate::pso::PsoDeviceExt;
use crate::pbr::PointLightBlockGpu;
use crate::temporal::HDR_FORMAT;
use bytemuck::{bytes_of, Pod, Zeroable};
use glam::{Mat4, Vec3};

pub const FROXEL_W: u32 = 160;
pub const FROXEL_H: u32 = 90;
pub const FROXEL_D: u32 = 128;
pub const MAX_WEATHER_FRONTS_GPU: usize = 16;

/// GPU-packed regional weather front disc consumed by froxel fog and storm-wall passes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct WeatherFrontGpu {
    /// `[center_x, center_z, radius_m, visibility_m]`
    pub center_radius_vis: [f32; 4],
    /// `[fog_r, fog_g, fog_b, active_strength]`
    pub tint_strength: [f32; 4],
    /// `[wall_height_m, approach_factor, cloud_coverage, edge_fade_m]`
    pub wall_approach_cloud: [f32; 4],
    /// `[approach_sky_r, approach_sky_g, approach_sky_b, 0.0]`
    pub approach_tint_pad: [f32; 4],
}

/// GPU uniform block for the 160×90×128 froxel volumetric fog passes.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct FroxelUniformsGpu {
    pub inv_view_proj: [[f32; 4]; 4],
    /// `xyz = camera_pos`, `w = znear_fog`
    pub camera_pos_near: [f32; 4],
    /// `x = zfar_fog`, `y = height_falloff`, `z = base_visibility_m`, `w = time_s`
    pub fog_far_falloff_base_vis: [f32; 4],
    /// `rgb = base_fog_color`, `w = active_front_count`
    pub base_fog_color_count: [f32; 4],
    /// `xyz = sun_dir`, `w = sun_intensity`
    pub sun_dir_intensity: [f32; 4],
    /// `rgb = sun_color`, `w = anisotropy_g`
    pub sun_color_phase: [f32; 4],
    /// `xyz = moon_dir`, `w = moon_intensity`
    pub moon_dir_intensity: [f32; 4],
    /// `rgb = moon_color`, `w = sky_flash_intensity`
    pub moon_color_flash: [f32; 4],
    /// `rgb = approach_light_tint`, `w = approach_factor`
    pub approach_tint_factor: [f32; 4],
    /// `xyz = camera_forward`, `w = camera_znear`
    pub cam_fwd_znear: [f32; 4],
    /// `x = camera_zfar`, `y = 0`, `z = 0`, `w = 0`
    pub cam_zfar_pad: [f32; 4],
    pub fronts: [WeatherFrontGpu; MAX_WEATHER_FRONTS_GPU],
}

impl Default for FroxelUniformsGpu {
    fn default() -> Self {
        Self::zeroed()
    }
}

/// Measured hardware GPU timestamps for a single frame of 160×90×128 froxel volumetric fog.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FroxelGpuTiming {
    pub inject_ms: f64,
    pub integrate_ms: f64,
    pub composite_ms: f64,
    pub total_ms: f64,
}

const FROXEL_COMPUTE_WGSL: &str = r#"
const FROXEL_W: u32 = 160u;
const FROXEL_H: u32 = 90u;
const FROXEL_D: u32 = 128u;
const LN_10: f32 = 2.3025851;
const PI: f32 = 3.14159265;

struct WeatherFrontGpu {
    center_radius_vis: vec4<f32>,
    tint_strength: vec4<f32>,
    wall_approach_cloud: vec4<f32>,
    approach_tint_pad: vec4<f32>,
};

struct FroxelUniforms {
    inv_view_proj: mat4x4<f32>,
    camera_pos_near: vec4<f32>,
    fog_far_falloff_base_vis: vec4<f32>,
    base_fog_color_count: vec4<f32>,
    sun_dir_intensity: vec4<f32>,
    sun_color_phase: vec4<f32>,
    moon_dir_intensity: vec4<f32>,
    moon_color_flash: vec4<f32>,
    approach_tint_factor: vec4<f32>,
    cam_fwd_znear: vec4<f32>,
    cam_zfar_pad: vec4<f32>,
    fronts: array<WeatherFrontGpu, 16>,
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

@group(0) @binding(0) var<uniform> u: FroxelUniforms;
@group(0) @binding(1) var<uniform> point_lights: PointLightBlock;
@group(0) @binding(2) var scatter_ext_rw: texture_storage_3d<rgba16float, write>;

@group(1) @binding(0) var scatter_ext_ro: texture_3d<f32>;
@group(1) @binding(1) var integrated_rw: texture_storage_3d<rgba16float, write>;

fn slice_to_depth(k: f32) -> f32 {
    let zn = max(u.camera_pos_near.w, 0.1);
    let zf = max(u.fog_far_falloff_base_vis.x, zn + 1.0);
    return zn * pow(zf / zn, clamp(k / f32(FROXEL_D), 0.0, 1.0));
}

fn hg_phase(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 0.04);
    return (1.0 - g2) / (4.0 * PI * pow(denom, 1.5));
}

fn froxel_world_pos(uv: vec2<f32>, linear_depth: f32) -> vec3<f32> {
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let far_clip = u.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    let far_world = far_clip.xyz / max(far_clip.w, 1.0e-5);
    let ray_dir = normalize(far_world - u.camera_pos_near.xyz);
    let cos_fwd = max(dot(ray_dir, normalize(u.cam_fwd_znear.xyz)), 0.15);
    return u.camera_pos_near.xyz + ray_dir * (linear_depth / cos_fwd);
}

@compute @workgroup_size(8, 8, 1)
fn inject_scatter_cs(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= FROXEL_W || gid.y >= FROXEL_H || gid.z >= FROXEL_D) {
        return;
    }
    let uv = (vec2<f32>(f32(gid.x), f32(gid.y)) + vec2<f32>(0.5)) / vec2<f32>(f32(FROXEL_W), f32(FROXEL_H));
    let z_mid = slice_to_depth(f32(gid.z) + 0.5);
    let wp = froxel_world_pos(uv, z_mid);
    let view_dir = normalize(wp - u.camera_pos_near.xyz);

    let base_vis = max(u.fog_far_falloff_base_vis.z, 1.0);
    let base_sigma = LN_10 / base_vis;
    var sigma = base_sigma;
    var fog_col = u.base_fog_color_count.rgb;
    var max_cloud = 0.0;

    let front_count = min(u32(u.base_fog_color_count.w + 0.5), 16u);
    for (var i = 0u; i < front_count; i = i + 1u) {
        let f = u.fronts[i];
        let strength = f.tint_strength.w;
        let rad = f.center_radius_vis.z;
        if (strength <= 1.0e-4 || rad <= 1.0e-2) {
            continue;
        }
        let d = length(wp.xz - f.center_radius_vis.xy);
        if (d < rad) {
            let fade_band = max(min(f.wall_approach_cloud.w, rad * 0.35), 1.0);
            let inner = max(rad - fade_band, 0.0);
            var sw = 1.0;
            if (d > inner) {
                let t = clamp((rad - d) / fade_band, 0.0, 1.0);
                sw = t * t * (3.0 - 2.0 * t);
            }
            let w = sw * strength;
            let f_sigma = LN_10 / max(f.center_radius_vis.w, 1.0);
            sigma += w * max(f_sigma - base_sigma, 0.0);
            fog_col = mix(fog_col, f.tint_strength.rgb, w);
            max_cloud = max(max_cloud, w * clamp(f.wall_approach_cloud.z, 0.0, 1.0));
        }
    }

    // Optional altitude falloff (0.0 keeps horizontal homogeneity matching visibility_between exactly).
    let h_fall = max(u.fog_far_falloff_base_vis.y, 0.0);
    if (h_fall > 1.0e-5) {
        let height_scale = exp(-max(wp.y - 2.0, 0.0) * h_fall);
        sigma = sigma * mix(0.25, 1.0, height_scale);
    }

    // Directional sun + moon + ambient + storm approach tint + sky flash.
    // Overcast storm clouds attenuate direct sunlight so storm fog stays atmospheric instead of clipping white.
    let sun_dir = normalize(u.sun_dir_intensity.xyz);
    let sun_int = max(u.sun_dir_intensity.w, 0.0);
    let eff_sun = min(sun_int, 1.8) * (1.0 - 0.78 * max_cloud);
    let g = clamp(u.sun_color_phase.w, 0.0, 0.90);
    let sun_phase = hg_phase(dot(view_dir, sun_dir), g);
    let approach_tint = mix(vec3<f32>(1.0), u.approach_tint_factor.rgb, clamp(u.approach_tint_factor.w, 0.0, 1.0));

    let moon_dir = normalize(u.moon_dir_intensity.xyz);
    let moon_int = max(u.moon_dir_intensity.w, 0.0);
    let moon_phase = hg_phase(dot(view_dir, moon_dir), 0.35);

    let amb_scale = mix(0.28 + 0.10 * min(sun_int, 1.5), 0.42, max_cloud) + 0.14 * moon_int;
    var lighting = fog_col * amb_scale * approach_tint;
    lighting += u.sun_color_phase.rgb * eff_sun * (0.22 + 1.4 * sun_phase) * fog_col * approach_tint;
    lighting += u.moon_color_flash.rgb * moon_int * (0.28 + 1.2 * moon_phase) * fog_col;
    lighting += vec3<f32>(0.75, 0.85, 1.0) * max(u.moon_color_flash.w, 0.0) * 0.12;

    // Local point and spot lights (flashlight cones visibly illuminate volumetric fog).
    let light_count = min(point_lights.count_flags.x, 128u);
    for (var li = 0u; li < light_count; li = li + 1u) {
        let pl = point_lights.lights[li];
        let to_l = pl.position_radius.xyz - wp;
        let dist = length(to_l);
        let rad = max(pl.position_radius.w, 0.1);
        if (dist >= rad) {
            continue;
        }
        let l_dir = to_l / max(dist, 1.0e-4);
        let ratio = dist / rad;
        let r2 = ratio * ratio;
        let window = max(1.0 - r2 * r2, 0.0);
        var atten = (window * window) / (dist * dist + 0.35);
        let outer_cos = pl.direction_cone.w;
        if (outer_cos > -1.0) {
            let spot_dir = normalize(pl.direction_cone.xyz);
            let cos_a = dot(-l_dir, spot_dir);
            let inner_cos = min(outer_cos + 0.08, 0.999);
            let cone = smoothstep(outer_cos, inner_cos, cos_a);
            atten *= cone;
        }
        if (atten > 1.0e-5) {
            let p_spot = hg_phase(dot(view_dir, -l_dir), 0.55);
            lighting += pl.color_intensity.rgb * pl.color_intensity.w * atten * (0.45 + 3.2 * p_spot);
        }
    }

    textureStore(scatter_ext_rw, vec3<i32>(gid), vec4<f32>(lighting * sigma, sigma));
}

@compute @workgroup_size(8, 8, 1)
fn integrate_froxels_cs(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= FROXEL_W || gid.y >= FROXEL_H) {
        return;
    }
    let uv = (vec2<f32>(f32(gid.x), f32(gid.y)) + vec2<f32>(0.5)) / vec2<f32>(f32(FROXEL_W), f32(FROXEL_H));
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let far_clip = u.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    let far_world = far_clip.xyz / max(far_clip.w, 1.0e-5);
    let ray_dir = normalize(far_world - u.camera_pos_near.xyz);
    let cos_fwd = max(dot(ray_dir, normalize(u.cam_fwd_znear.xyz)), 0.15);
    let inv_cos_fwd = 1.0 / cos_fwd;

    var accum_scatter = vec3<f32>(0.0);
    var transmittance = 1.0;
    var prev_z = 0.0;

    for (var k = 0u; k < FROXEL_D; k = k + 1u) {
        let next_z = slice_to_depth(f32(k + 1u));
        let dz = max(next_z - prev_z, 1.0e-4) * inv_cos_fwd;
        prev_z = next_z;

        let cell = textureLoad(scatter_ext_ro, vec3<i32>(i32(gid.x), i32(gid.y), i32(k)), 0);
        let scatter = cell.rgb;
        let sigma = max(cell.a, 0.0);
        let slice_t = exp(-sigma * dz);
        let slice_int = select(scatter * dz, scatter * (1.0 - slice_t) / sigma, sigma > 1.0e-5);
        accum_scatter += transmittance * slice_int;
        transmittance *= slice_t;

        textureStore(
            integrated_rw,
            vec3<i32>(i32(gid.x), i32(gid.y), i32(k)),
            vec4<f32>(accum_scatter, transmittance)
        );
    }
}
"#;

const FROXEL_COMPOSITE_WGSL: &str = r#"
struct FroxelUniforms {
    inv_view_proj: mat4x4<f32>,
    camera_pos_near: vec4<f32>,
    fog_far_falloff_base_vis: vec4<f32>,
    base_fog_color_count: vec4<f32>,
    sun_dir_intensity: vec4<f32>,
    sun_color_phase: vec4<f32>,
    moon_dir_intensity: vec4<f32>,
    moon_color_flash: vec4<f32>,
    approach_tint_factor: vec4<f32>,
    cam_fwd_znear: vec4<f32>,
    cam_zfar_pad: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: FroxelUniforms;
@group(0) @binding(1) var integrated_tex: texture_3d<f32>;
@group(0) @binding(2) var integrated_samp: sampler;
@group(0) @binding(3) var scene_depth: texture_depth_2d;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let xy = p[vid];
    var out: VsOut;
    out.pos = vec4<f32>(xy, 0.0, 1.0);
    out.uv = vec2<f32>(xy.x * 0.5 + 0.5, 0.5 - xy.y * 0.5);
    return out;
}

fn linear_eye_depth(depth_ndc: f32) -> f32 {
    let zn = max(u.cam_fwd_znear.w, 0.01);
    let zf = max(u.cam_zfar_pad.x, zn + 1.0);
    return (zn * zf) / max(zf - depth_ndc * (zf - zn), 1.0e-5);
}

fn slice_depth_comp(k: f32) -> f32 {
    let zn = max(u.camera_pos_near.w, 0.1);
    let zf = max(u.fog_far_falloff_base_vis.x, zn + 1.0);
    return zn * pow(zf / zn, clamp(k / 128.0, 0.0, 1.0));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<f32>(textureDimensions(scene_depth));
    let px = vec2<i32>(clamp(in.uv * dims, vec2<f32>(0.0), dims - vec2<f32>(1.0)));
    let d_ndc = textureLoad(scene_depth, px, 0);
    let fog_near = max(u.camera_pos_near.w, 0.1);
    let fog_far = max(u.fog_far_falloff_base_vis.x, fog_near + 1.0);

    var lin_d = fog_far;
    if (d_ndc < 0.99995) {
        lin_d = linear_eye_depth(d_ndc);
    }
    let k_f = log(max(lin_d, fog_near) / fog_near) / log(fog_far / fog_near) * 128.0;
    var fog = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    if (k_f >= 1.0) {
        let slice_w = clamp((k_f - 0.5) / 128.0, 0.5 / 128.0, 127.5 / 128.0);
        fog = textureSampleLevel(integrated_tex, integrated_samp, vec3<f32>(in.uv, slice_w), 0.0);
    } else {
        let first = textureSampleLevel(integrated_tex, integrated_samp, vec3<f32>(in.uv, 0.5 / 128.0), 0.0);
        let t = clamp(lin_d / max(slice_depth_comp(1.0), 1.0e-4), 0.0, 1.0);
        fog = mix(vec4<f32>(0.0, 0.0, 0.0, 1.0), first, t);
    }
    // Premultiplied blend: dst_out = fog.rgb * 1.0 + dst_in * fog.a
    return vec4<f32>(fog.rgb, clamp(fog.a, 0.0, 1.0));
}
"#;

pub struct FroxelFogPass {
    uniform_buf: wgpu::Buffer,
    light_buf: wgpu::Buffer,
    _scatter_ext_tex: wgpu::Texture,
    _integrated_tex: wgpu::Texture,
    integrated_view: wgpu::TextureView,
    integrated_sampler: wgpu::Sampler,
    inject_pipe: wgpu::ComputePipeline,
    integrate_pipe: wgpu::ComputePipeline,
    inject_bg: wgpu::BindGroup,
    integrate_u_bg: wgpu::BindGroup,
    integrate_tex_bg: wgpu::BindGroup,
    composite_bgl: wgpu::BindGroupLayout,
    composite_hdr_pipe: wgpu::RenderPipeline,
    composite_srgb_pipe: wgpu::RenderPipeline,
    composite_output_pipe: wgpu::RenderPipeline,
    cached_comp_bg: Option<(u64, wgpu::BindGroup)>,
}

impl FroxelFogPass {
    pub fn new(
        device: &wgpu::Device,
        srgb_format: wgpu::TextureFormat,
        output_format: wgpu::TextureFormat,
    ) -> Self {
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-froxel-uniforms"),
            size: std::mem::size_of::<FroxelUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let light_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-froxel-lights"),
            size: std::mem::size_of::<PointLightBlockGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let make_vol = |label: &str| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: FROXEL_W,
                    height: FROXEL_H,
                    depth_or_array_layers: FROXEL_D,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let scatter_ext_tex = make_vol("aether-froxel-scatter-ext");
        let integrated_tex = make_vol("aether-froxel-integrated");
        let scatter_ext_view = scatter_ext_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let integrated_view = integrated_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let integrated_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-froxel-samp"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let cs_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-froxel-cs"),
            source: wgpu::ShaderSource::Wgsl(FROXEL_COMPUTE_WGSL.into()),
        });

        let inject_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-froxel-inject-bgl"),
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
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D3,
                    },
                    count: None,
                },
            ],
        });
        let inject_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-froxel-inject-bg"),
            layout: &inject_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: light_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&scatter_ext_view),
                },
            ],
        });
        let inject_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-froxel-inject-pl"),
            bind_group_layouts: &[Some(&inject_bgl)],
            immediate_size: 0,
        });
        let inject_pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-froxel-inject"),
            layout: Some(&inject_pl),
            module: &cs_mod,
            entry_point: Some("inject_scatter_cs"),
            compilation_options: Default::default(),
            cache: None,
        });

        let integrate_u_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-froxel-int-u-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let integrate_u_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-froxel-int-u-bg"),
            layout: &integrate_u_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });
        let integrate_tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-froxel-int-t-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D3,
                    },
                    count: None,
                },
            ],
        });
        let integrate_tex_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-froxel-int-t-bg"),
            layout: &integrate_tex_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&scatter_ext_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&integrated_view),
                },
            ],
        });
        let integrate_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-froxel-integrate-pl"),
            bind_group_layouts: &[Some(&integrate_u_bgl), Some(&integrate_tex_bgl)],
            immediate_size: 0,
        });
        let integrate_pipe = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-froxel-integrate"),
            layout: Some(&integrate_pl),
            module: &cs_mod,
            entry_point: Some("integrate_froxels_cs"),
            compilation_options: Default::default(),
            cache: None,
        });

        let comp_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-froxel-comp-wgsl"),
            source: wgpu::ShaderSource::Wgsl(FROXEL_COMPOSITE_WGSL.into()),
        });
        let composite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-froxel-comp-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let comp_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-froxel-comp-pl"),
            bind_group_layouts: &[Some(&composite_bgl)],
            immediate_size: 0,
        });

        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::SrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let make_comp_pipe = |format: wgpu::TextureFormat, entry: &str, label: &str| {
            device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&comp_pl),
                vertex: wgpu::VertexState {
                    module: &comp_mod,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &comp_mod,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(blend),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let composite_hdr_pipe = make_comp_pipe(HDR_FORMAT, "fs_main", "aether-froxel-comp-hdr");
        let composite_srgb_pipe = make_comp_pipe(srgb_format, "fs_main", "aether-froxel-comp-srgb");
        let composite_output_pipe =
            make_comp_pipe(output_format, "fs_main", "aether-froxel-comp-output");

        Self {
            uniform_buf,
            light_buf,
            _scatter_ext_tex: scatter_ext_tex,
            _integrated_tex: integrated_tex,
            integrated_view,
            integrated_sampler,
            inject_pipe,
            integrate_pipe,
            inject_bg,
            integrate_u_bg,
            integrate_tex_bg,
            composite_bgl,
            composite_hdr_pipe,
            composite_srgb_pipe,
            composite_output_pipe,
            cached_comp_bg: None,
        }
    }

    fn ensure_composite_bg(
        &mut self,
        device: &wgpu::Device,
        depth_view: &wgpu::TextureView,
        depth_gen: u64,
    ) {
        let needs_rebuild = self
            .cached_comp_bg
            .as_ref()
            .is_none_or(|(g, _)| *g != depth_gen);
        if needs_rebuild {
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-froxel-comp-bg"),
                layout: &self.composite_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.integrated_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.integrated_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(depth_view),
                    },
                ],
            });
            self.cached_comp_bg = Some((depth_gen, bg));
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn execute(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        uniforms: &FroxelUniformsGpu,
        lights: &PointLightBlockGpu,
        depth_view: &wgpu::TextureView,
        depth_gen: u64,
        hdr_target: Option<&wgpu::TextureView>,
        srgb_target: Option<&wgpu::TextureView>,
        output_target: Option<&wgpu::TextureView>,
        timestamps: Option<(&wgpu::QuerySet, u32)>,
    ) {
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(uniforms));
        queue.write_buffer(&self.light_buf, 0, bytes_of(lights));

        // 1. Inject regional density & multi-light scattering into 160x90x128 froxels.
        {
            let ts = timestamps.map(|(set, base)| wgpu::ComputePassTimestampWrites {
                query_set: set,
                beginning_of_pass_write_index: Some(base),
                end_of_pass_write_index: Some(base + 1),
            });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-froxel-inject"),
                timestamp_writes: ts,
            });
            pass.set_pipeline(&self.inject_pipe);
            pass.set_bind_group(0, &self.inject_bg, &[]);
            pass.dispatch_workgroups(FROXEL_W.div_ceil(8), FROXEL_H.div_ceil(8), FROXEL_D);
        }

        // 2. Front-to-back Beer-Lambert integration along Z.
        {
            let ts = timestamps.map(|(set, base)| wgpu::ComputePassTimestampWrites {
                query_set: set,
                beginning_of_pass_write_index: Some(base + 2),
                end_of_pass_write_index: Some(base + 3),
            });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("aether-froxel-integrate"),
                timestamp_writes: ts,
            });
            pass.set_pipeline(&self.integrate_pipe);
            pass.set_bind_group(0, &self.integrate_u_bg, &[]);
            pass.set_bind_group(1, &self.integrate_tex_bg, &[]);
            pass.dispatch_workgroups(FROXEL_W.div_ceil(8), FROXEL_H.div_ceil(8), 1);
        }

        // 3. Depth-aware trilinear composite onto HDR and/or sRGB target (cached bind group).
        self.ensure_composite_bg(device, depth_view, depth_gen);
        let comp_bg = &self.cached_comp_bg.as_ref().expect("cached comp_bg").1;

        let mut composite_into = |view: &wgpu::TextureView,
                                  pipe: &wgpu::RenderPipeline,
                                  write_ts: bool| {
            let ts = if write_ts {
                timestamps.map(|(set, base)| wgpu::RenderPassTimestampWrites {
                    query_set: set,
                    beginning_of_pass_write_index: Some(base + 4),
                    end_of_pass_write_index: Some(base + 5),
                })
            } else {
                None
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-froxel-composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: ts,
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, comp_bg, &[]);
            pass.draw(0..3, 0..1);
        };

        let mut wrote_ts = false;
        if let Some(hdr) = hdr_target {
            composite_into(hdr, &self.composite_hdr_pipe, true);
            wrote_ts = true;
        }
        if let Some(srgb) = srgb_target {
            composite_into(srgb, &self.composite_srgb_pipe, !wrote_ts);
            wrote_ts = true;
        }
        if let Some(out) = output_target {
            composite_into(out, &self.composite_output_pipe, !wrote_ts);
        }
    }
}

/// Helper to build camera forward vector + inverse view-proj for [`FroxelUniformsGpu`].
pub fn camera_forward(eye: [f32; 3], target: [f32; 3]) -> [f32; 3] {
    (Vec3::from_array(target) - Vec3::from_array(eye))
        .try_normalize()
        .unwrap_or(Vec3::NEG_Z)
        .to_array()
}

pub fn inv_vp_array(vp: Mat4) -> [[f32; 4]; 4] {
    vp.inverse().to_cols_array_2d()
}
