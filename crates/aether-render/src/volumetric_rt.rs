//! True Hardware-Ray-Traced Volumetric God-Rays & Shadowed Atmospheric Scattering
//! (DX12 DXR 1.1 / Vulkan `VK_KHR_ray_query`).
//!
//! Marches jittered stratified volumetric steps from the camera to scene depth at half resolution,
//! casting real hardware `ray_query` shadow rays against the scene TLAS toward BOTH the directional
//! sun/moon AND active shadow-casting point lights (lanterns, campfires, muzzle flashes) with
//! dual-lobe Henyey-Greenstein phase scattering, exponential height falloff, 3D FBM wind wisps,
//! temporal stabilization, and a depth-aware 3×3 bilateral HDR composite before bloom & AgX.
//!
//! Zero GPU/VRAM overhead when `VolumetricRtConfig::enabled == false`.

use crate::pso::PsoDeviceExt;
use crate::temporal::HDR_FORMAT;
use bytemuck::{bytes_of, Pod, Zeroable};
use glam::Mat4;

/// Configuration for true hardware-ray-traced volumetric god-rays & shadowed mist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumetricRtConfig {
    /// Enable hardware-ray-traced volumetric god-rays (default `false` -> zero cost).
    pub enabled: bool,
    /// Base atmospheric scattering density (`0.005..=0.20`, default `0.040`).
    pub density: f32,
    /// Scattering albedo intensity multiplier (default `1.0`).
    pub scattering: f32,
    /// Forward Mie scattering anisotropy `g` (`0.0..=0.92`, default `0.74`).
    pub anisotropy_g: f32,
    /// Exponential vertical height density falloff per meter (default `0.16`).
    pub height_falloff: f32,
    /// Maximum volumetric ray-march distance in meters (default `34.0`).
    pub max_distance_m: f32,
    /// Ray-march samples per half-res pixel (`8..=40`, default `24`).
    pub steps: u32,
    /// Multiplier on sun/moon crepuscular shafts (default `1.35`).
    pub sun_boost: f32,
    /// Multiplier on shadowed point-light volumetric glow (default `0.90`).
    pub point_light_boost: f32,
    /// Base atmospheric mist tint (linear RGB).
    pub fog_color: [f32; 3],
}

impl Default for VolumetricRtConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            density: 0.040,
            scattering: 1.0,
            anisotropy_g: 0.74,
            height_falloff: 0.16,
            max_distance_m: 34.0,
            steps: 24,
            sun_boost: 1.35,
            point_light_boost: 0.90,
            fog_color: [0.92, 0.88, 0.80],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct VolRtUniforms {
    inv_view_proj: [[f32; 4]; 4],
    full_extent: [u32; 2],
    half_extent: [u32; 2],
    depth_range: [f32; 2],
    steps: u32,
    frame_idx: u32,
    /// x = density, y = scattering, z = anisotropy_g, w = height_falloff
    params0: [f32; 4],
    /// x = max_distance_m, y = sun_boost, z = point_light_boost, w = temporal_valid
    params1: [f32; 4],
    /// rgb = fog_color, w = sim_time_s
    fog_time: [f32; 4],
}

const VOL_RT_WGSL: &str = r#"
enable wgpu_ray_query;

const PI: f32 = 3.14159265359;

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

struct VolRtUniforms {
    inv_view_proj: mat4x4<f32>,
    full_extent: vec2<u32>,
    half_extent: vec2<u32>,
    depth_range: vec2<f32>,
    steps: u32,
    frame_idx: u32,
    params0: vec4<f32>,
    params1: vec4<f32>,
    fog_time: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var<uniform> point_lights: PointLightBlock;

@group(1) @binding(0) var<uniform> vol: VolRtUniforms;
@group(1) @binding(1) var scene_depth: texture_depth_2d;
@group(1) @binding(2) var prev_vol: texture_2d<f32>;

@group(2) @binding(0) var occluders: acceleration_structure;

@vertex
fn vs_vol(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    let pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    return vec4<f32>(pts[idx], 0.0, 1.0);
}

fn ign(p: vec2<f32>, frame_i: f32) -> f32 {
    let q = p + vec2<f32>(5.588238 * frame_i, 7.123456 * frame_i);
    return fract(52.9829189 * fract(dot(q, vec2<f32>(0.06711056, 0.00583715))));
}

fn hash3(p: vec3<f32>) -> f32 {
    let q = fract(p * 0.1031);
    let r = q + dot(q, q.yzx + vec3<f32>(33.33));
    return fract((r.x + r.y) * r.z);
}

fn noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (vec3<f32>(3.0) - 2.0 * f);
    let n000 = hash3(i + vec3<f32>(0.0, 0.0, 0.0));
    let n100 = hash3(i + vec3<f32>(1.0, 0.0, 0.0));
    let n010 = hash3(i + vec3<f32>(0.0, 1.0, 0.0));
    let n110 = hash3(i + vec3<f32>(1.0, 1.0, 0.0));
    let n001 = hash3(i + vec3<f32>(0.0, 0.0, 1.0));
    let n101 = hash3(i + vec3<f32>(1.0, 0.0, 1.0));
    let n011 = hash3(i + vec3<f32>(0.0, 1.0, 1.0));
    let n111 = hash3(i + vec3<f32>(1.0, 1.0, 1.0));
    let nx00 = mix(n000, n100, u.x);
    let nx10 = mix(n010, n110, u.x);
    let nx01 = mix(n001, n101, u.x);
    let nx11 = mix(n011, n111, u.x);
    return mix(mix(nx00, nx10, u.y), mix(nx01, nx11, u.y), u.z);
}

fn hg_phase(cos_t: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / (4.0 * PI * pow(max(1.0 + g2 - 2.0 * g * cos_t, 0.04), 1.5));
}

fn trace_air_vis(origin: vec3<f32>, dir: vec3<f32>, max_t: f32) -> f32 {
    var ray: ray_query;
    rayQueryInitialize(&ray, occluders, RayDesc(5u, 0xffu, 0.01, max_t, origin, dir));
    rayQueryProceed(&ray);
    return select(0.0, 1.0, rayQueryGetCommittedIntersection(&ray).kind == RAY_QUERY_INTERSECTION_NONE);
}

fn world_from_uv_depth(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, depth, 1.0);
    let wp = vol.inv_view_proj * ndc;
    return wp.xyz / max(wp.w, 1.0e-6);
}

@fragment
fn fs_vol_march(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let hpx = clamp(vec2<i32>(clip.xy), vec2<i32>(0), vec2<i32>(vol.half_extent) - vec2<i32>(1));
    let fpx = clamp(hpx * 2 + vec2<i32>(1), vec2<i32>(0), vec2<i32>(vol.full_extent) - vec2<i32>(1));
    let uv = (vec2<f32>(fpx) + vec2<f32>(0.5)) / max(vec2<f32>(vol.full_extent), vec2<f32>(1.0));
    let depth = textureLoad(scene_depth, fpx, 0);

    let cam = frame.camera_pos.xyz;
    let wp = world_from_uv_depth(uv, select(depth, 0.9999, depth >= 1.0));
    let to_p = wp - cam;
    let hit_dist = length(to_p);
    let ray_dir = to_p / max(hit_dist, 1.0e-5);
    let march_dist = min(hit_dist, vol.params1.x);

    let steps = max(vol.steps, 4u);
    let ds = march_dist / f32(steps);
    let jitter = ign(clip.xy, f32(vol.frame_idx));
    let base_density = vol.params0.x;
    let scat_mult = vol.params0.y;
    let g_fwd = clamp(vol.params0.z, 0.0, 0.92);
    let h_falloff = vol.params0.w;
    let sun_boost = vol.params1.y;
    let pt_boost = vol.params1.z;
    let fog_tint = vol.fog_time.rgb;
    let sim_t = vol.fog_time.w;

    let sun_dir = normalize(frame.light_dir.xyz);
    let sun_rad = frame.light_color.xyz * frame.light_dir.w;
    let cos_sun = dot(ray_dir, sun_dir);
    let sun_phase = mix(hg_phase(cos_sun, g_fwd), hg_phase(cos_sun, -0.22), 0.25);
    let pcount = min(point_lights.count_flags.x, 8u);

    var transmittance = 1.0;
    var inscatter = vec3<f32>(0.0);

    for (var i = 0u; i < steps; i += 1u) {
        let t = (f32(i) + jitter) * ds;
        let pos = cam + ray_dir * t;
        let h_atten = exp(-max(pos.y, 0.0) * h_falloff);
        let drift = pos * 0.28 + vec3<f32>(sim_t * 0.18, -sim_t * 0.05, sim_t * 0.11);
        let wisp = 0.65 + 0.70 * noise3(drift);
        let near_fade = smoothstep(0.45, 2.2, t);
        let sigma = base_density * h_atten * wisp * near_fade;
        if sigma <= 1.0e-5 {
            continue;
        }

        var step_light = vec3<f32>(0.0);
        // 1. Hardware-ray-traced Sun/Moon Crepuscular God-Ray Shadowing
        if frame.light_dir.w > 0.0 && sun_boost > 0.001 {
            let vis = trace_air_vis(pos, sun_dir, 1e5);
            step_light += sun_rad * (vis * sun_phase * sun_boost);
        }
        // 2. Ambient sky/mist fill (kept subtle so shadowed air stays crisp and sunlit shafts pop)
        step_light += mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, 0.65) * (frame.ibl_sky.w * 0.009);

        // 3. Hardware-ray-traced Point Light Volumetric Shafts (campfires, lanterns, muzzle flashes)
        if pt_boost > 0.001 && pcount > 0u {
            for (var li = 0u; li < pcount; li += 1u) {
                let pl = point_lights.lights[li];
                let to_l = pl.position_radius.xyz - pos;
                let d_sq = dot(to_l, to_l);
                let r_max = pl.position_radius.w;
                if d_sq >= r_max * r_max || d_sq < 0.01 {
                    continue;
                }
                let d = sqrt(d_sq);
                let l_dir = to_l / d;
                let ratio = d / r_max;
                let w_win = max(1.0 - ratio * ratio * ratio * ratio, 0.0);
                let atten = (w_win * w_win) / max(d_sq + 0.18, 0.18);
                let p_vis = trace_air_vis(pos, l_dir, max(d - 0.05, 0.02));
                let p_phase = mix(hg_phase(dot(ray_dir, l_dir), 0.45), 1.0 / (4.0 * PI), 0.45);
                step_light += pl.color_intensity.rgb * (pl.color_intensity.w * atten * p_vis * p_phase * pt_boost);
            }
        }

        let step_ext = exp(-sigma * ds);
        let scatter_int = (1.0 - step_ext);
        inscatter += transmittance * step_light * fog_tint * (scat_mult * scatter_int);
        transmittance *= step_ext;
        if transmittance < 0.02 {
            break;
        }
    }

    var out_v = vec4<f32>(inscatter, clamp(transmittance, 0.0, 1.0));
    if vol.params1.w > 0.5 {
        let prev = textureLoad(prev_vol, hpx, 0);
        out_v = mix(prev, out_v, 0.28);
    }
    return out_v;
}

@group(0) @binding(0) var<uniform> comp_vol: VolRtUniforms;
@group(0) @binding(1) var comp_depth: texture_depth_2d;
@group(0) @binding(2) var comp_vol_tex: texture_2d<f32>;

fn lin_depth(d: f32) -> f32 {
    let n = comp_vol.depth_range.x;
    let f = comp_vol.depth_range.y;
    return n * f / max(f - d * (f - n), 1.0e-5);
}

@fragment
fn fs_vol_composite(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let fpx = clamp(vec2<i32>(clip.xy), vec2<i32>(0), vec2<i32>(comp_vol.full_extent) - vec2<i32>(1));
    let cd = textureLoad(comp_depth, fpx, 0);
    let ce = select(lin_depth(cd), comp_vol.depth_range.y, cd >= 1.0);
    let h_center = clamp(fpx / 2, vec2<i32>(0), vec2<i32>(comp_vol.half_extent) - vec2<i32>(1));
    let h_max = vec2<i32>(comp_vol.half_extent) - vec2<i32>(1);

    var acc = vec4<f32>(0.0);
    var wsum = 0.0;
    for (var dy = -1; dy <= 1; dy += 1) {
        for (var dx = -1; dx <= 1; dx += 1) {
            let hp = clamp(h_center + vec2<i32>(dx, dy), vec2<i32>(0), h_max);
            let tf = clamp(hp * 2 + vec2<i32>(1), vec2<i32>(0), vec2<i32>(comp_vol.full_extent) - vec2<i32>(1));
            let td = textureLoad(comp_depth, tf, 0);
            let te = select(lin_depth(td), comp_vol.depth_range.y, td >= 1.0);
            let dz = abs(te - ce) / max(ce * 0.14, 0.25);
            let spatial = select(select(0.45, 0.72, dx == 0 || dy == 0), 1.0, dx == 0 && dy == 0);
            let w = spatial * exp(-dz * dz);
            acc += textureLoad(comp_vol_tex, hp, 0) * w;
            wsum += w;
        }
    }
    let v = acc / max(wsum, 1.0e-4);
    // Blend state uses dst = dst * src.a + src.rgb  (One, SrcAlpha) -> exact transmittance + inscatter!
    return vec4<f32>(max(v.rgb, vec3<f32>(0.0)), clamp(v.a, 0.0, 1.0));
}
"#;

pub(crate) struct VolumetricRtPass {
    full_width: u32,
    full_height: u32,
    half_width: u32,
    half_height: u32,
    uniform_buf: wgpu::Buffer,
    _vol_tex: [wgpu::Texture; 2],
    vol_view: [wgpu::TextureView; 2],
    read_slot: usize,
    history_valid: bool,
    frame_idx: u32,
    march_bgl: wgpu::BindGroupLayout,
    march_bg: [wgpu::BindGroup; 2],
    comp_bgl: wgpu::BindGroupLayout,
    comp_bg: [wgpu::BindGroup; 2],
    march_pipeline: wgpu::RenderPipeline,
    comp_pipeline: wgpu::RenderPipeline,
}

fn create_vol_tex(device: &wgpu::Device, w: u32, h: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-vol-rt-half"),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn create_march_bgs(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    depth_view: &wgpu::TextureView,
    vol_views: &[wgpu::TextureView; 2],
) -> [wgpu::BindGroup; 2] {
    std::array::from_fn(|slot| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-vol-rt-march-bg"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&vol_views[slot]),
                },
            ],
        })
    })
}

fn create_comp_bgs(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    depth_view: &wgpu::TextureView,
    vol_views: &[wgpu::TextureView; 2],
) -> [wgpu::BindGroup; 2] {
    std::array::from_fn(|slot| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-vol-rt-comp-bg"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&vol_views[slot]),
                },
            ],
        })
    })
}

impl VolumetricRtPass {
    pub fn new(
        device: &wgpu::Device,
        full_width: u32,
        full_height: u32,
        frame_bgl: &wgpu::BindGroupLayout,
        ray_shadows_bgl: &wgpu::BindGroupLayout,
        depth_view: &wgpu::TextureView,
    ) -> Self {
        let half_width = full_width.div_ceil(2).max(1);
        let half_height = full_height.div_ceil(2).max(1);
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vol-rt-uniforms"),
            size: std::mem::size_of::<VolRtUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (t0, v0) = create_vol_tex(device, half_width, half_height);
        let (t1, v1) = create_vol_tex(device, half_width, half_height);
        let vol_view = [v0, v1];

        let march_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-vol-rt-march-bgl"),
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
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let comp_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-vol-rt-comp-bgl"),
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
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-vol-rt-wgsl"),
            source: wgpu::ShaderSource::Wgsl(VOL_RT_WGSL.into()),
        });

        let march_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-vol-rt-march-pl"),
            bind_group_layouts: &[Some(frame_bgl), Some(&march_bgl), Some(ray_shadows_bgl)],
            immediate_size: 0,
        });
        let march_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-vol-rt-march-pipe"),
            layout: Some(&march_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_vol"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_vol_march"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let comp_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-vol-rt-comp-pl"),
            bind_group_layouts: &[Some(&comp_bgl)],
            immediate_size: 0,
        });
        let comp_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-vol-rt-comp-pipe"),
            layout: Some(&comp_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_vol"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_vol_composite"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState {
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
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let march_bg = create_march_bgs(device, &march_bgl, &uniform_buf, depth_view, &vol_view);
        let comp_bg = create_comp_bgs(device, &comp_bgl, &uniform_buf, depth_view, &vol_view);

        Self {
            full_width,
            full_height,
            half_width,
            half_height,
            uniform_buf,
            _vol_tex: [t0, t1],
            vol_view,
            read_slot: 0,
            history_valid: false,
            frame_idx: 0,
            march_bgl,
            march_bg,
            comp_bgl,
            comp_bg,
            march_pipeline,
            comp_pipeline,
        }
    }

    pub fn reset(&mut self) {
        self.history_valid = false;
    }

    pub fn resize(
        &mut self,
        device: &wgpu::Device,
        full_width: u32,
        full_height: u32,
        depth_view: &wgpu::TextureView,
    ) {
        self.full_width = full_width;
        self.full_height = full_height;
        self.half_width = full_width.div_ceil(2).max(1);
        self.half_height = full_height.div_ceil(2).max(1);
        let (t0, v0) = create_vol_tex(device, self.half_width, self.half_height);
        let (t1, v1) = create_vol_tex(device, self.half_width, self.half_height);
        self._vol_tex = [t0, t1];
        self.vol_view = [v0, v1];
        self.history_valid = false;
        self.march_bg = create_march_bgs(device, &self.march_bgl, &self.uniform_buf, depth_view, &self.vol_view);
        self.comp_bg = create_comp_bgs(device, &self.comp_bgl, &self.uniform_buf, depth_view, &self.vol_view);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        cfg: &VolumetricRtConfig,
        inv_view_proj: Mat4,
        depth_range: [f32; 2],
        sim_time_s: f32,
        frame_bg: &wgpu::BindGroup,
        ray_shadows_bg: &wgpu::BindGroup,
        hdr_target: &wgpu::TextureView,
    ) {
        self.frame_idx = self.frame_idx.wrapping_add(1);
        let read = self.read_slot;
        let write = 1 - read;
        let u = VolRtUniforms {
            inv_view_proj: inv_view_proj.to_cols_array_2d(),
            full_extent: [self.full_width, self.full_height],
            half_extent: [self.half_width, self.half_height],
            depth_range,
            steps: cfg.steps.clamp(8, 40),
            frame_idx: self.frame_idx,
            params0: [
                cfg.density.clamp(0.0, 0.5),
                cfg.scattering.clamp(0.0, 4.0),
                cfg.anisotropy_g.clamp(0.0, 0.92),
                cfg.height_falloff.clamp(0.0, 2.0),
            ],
            params1: [
                cfg.max_distance_m.clamp(2.0, 120.0),
                cfg.sun_boost.clamp(0.0, 6.0),
                cfg.point_light_boost.clamp(0.0, 6.0),
                if self.history_valid { 1.0 } else { 0.0 },
            ],
            fog_time: [cfg.fog_color[0], cfg.fog_color[1], cfg.fog_color[2], sim_time_s],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&u));

        // 1. Half-res hardware-ray-traced volumetric ray-march
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-vol-rt-march"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.vol_view[write],
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.march_pipeline);
            pass.set_bind_group(0, frame_bg, &[]);
            pass.set_bind_group(1, &self.march_bg[read], &[]);
            pass.set_bind_group(2, ray_shadows_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // 2. Full-res depth-aware bilateral HDR composite (dst = dst * transmittance + inscatter)
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-vol-rt-composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: hdr_target,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.comp_pipeline);
            pass.set_bind_group(0, &self.comp_bg[write], &[]);
            pass.draw(0..3, 0..1);
        }

        self.read_slot = write;
        self.history_valid = true;
    }
}
