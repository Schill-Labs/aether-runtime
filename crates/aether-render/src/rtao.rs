//! True Hardware-Ray-Traced Micro-Contact Ambient Occlusion (RTAO) & Jimenez Multi-Bounce Colored AO
//! (DX12 DXR 1.1 / Vulkan `VK_KHR_ray_query`).
//!
//! Fires `4..=16` temporally-jittered cosine-weighted short-range hardware `ray_query` rays per pixel
//! against the real scene TLAS with smooth quadratic distance falloff `(1 - t/R)^2`, filters with a
//! depth+normal joint bilateral denoiser, and modulates linear HDR radiance using Jimenez's physically
//! grounded multi-bounce colored AO approximation (`ao_rgb = ao / (1 - albedo * (1 - ao) * 0.72)`),
//! grounding combat boots, sandbags, MOLLE pouches, and architectural carvings without dull gray mud.
//!
//! Zero GPU/VRAM overhead when `RtaoConfig::enabled == false`.

use crate::pso::PsoDeviceExt;
use crate::temporal::HDR_FORMAT;
use bytemuck::{bytes_of, Pod, Zeroable};
use glam::Mat4;

/// Configuration for hardware-ray-traced micro-contact ambient occlusion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RtaoConfig {
    /// Enable hardware-ray-traced micro-contact AO (default `false` -> zero cost).
    pub enabled: bool,
    /// Short-range physical occlusion search radius in meters (default `0.85`).
    pub radius_m: f32,
    /// Cosine-weighted hardware RT rays per half-res pixel (`2..=16`, default `8`).
    pub rays_per_pixel: u32,
    /// Occlusion strength multiplier (`0.0..=2.0`, default `1.15`).
    pub intensity: f32,
    /// Normal surface offset bias in meters to prevent self-intersection (default `0.012`).
    pub bias_m: f32,
}

impl Default for RtaoConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            radius_m: 0.85,
            rays_per_pixel: 8,
            intensity: 1.15,
            bias_m: 0.012,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RtaoUniforms {
    inv_view_proj: [[f32; 4]; 4],
    full_extent: [u32; 2],
    half_extent: [u32; 2],
    depth_range: [f32; 2],
    rays: u32,
    frame_idx: u32,
    /// x = radius_m, y = intensity, z = bias_m, w = temporal_valid
    params: [f32; 4],
}

const RTAO_TRACE_WGSL: &str = r#"
enable wgpu_ray_query;

const TWO_PI: f32 = 6.28318530718;

struct RtaoUniforms {
    inv_view_proj: mat4x4<f32>,
    full_extent: vec2<u32>,
    half_extent: vec2<u32>,
    depth_range: vec2<f32>,
    rays: u32,
    frame_idx: u32,
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> rtao: RtaoUniforms;
@group(0) @binding(1) var scene_depth: texture_depth_2d;
@group(0) @binding(2) var scene_aux: texture_2d<f32>;
@group(0) @binding(3) var prev_ao: texture_2d<f32>;

@group(1) @binding(0) var occluders: acceleration_structure;

@vertex
fn vs_rtao(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    let x = select(-1.0, 3.0, idx == 1u);
    let y = select(-1.0, 3.0, idx == 2u);
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn pcg_next(state: ptr<function, u32>) -> f32 {
    let old = *state;
    *state = old * 747796405u + 2891336453u;
    let word = ((old >> ((old >> 28u) + 4u)) ^ old) * 277803737u;
    let res = (word >> 22u) ^ word;
    return f32(res >> 8u) * (1.0 / 16777216.0);
}

fn reconstruct_world(fpx: vec2<i32>, depth: f32) -> vec3<f32> {
    let uv = (vec2<f32>(fpx) + vec2<f32>(0.5)) / max(vec2<f32>(rtao.full_extent), vec2<f32>(1.0));
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0, depth, 1.0);
    let wp = rtao.inv_view_proj * ndc;
    return wp.xyz / max(wp.w, 1.0e-6);
}

fn trace_ao_hit(origin: vec3<f32>, dir: vec3<f32>, bias: f32, radius: f32) -> f32 {
    var rq: ray_query;
    rayQueryInitialize(&rq, occluders, RayDesc(1u, 0xffu, bias, radius, origin, dir));
    rayQueryProceed(&rq);
    let hit = rayQueryGetCommittedIntersection(&rq);
    if hit.kind != RAY_QUERY_INTERSECTION_NONE {
        let falloff = clamp(1.0 - hit.t / radius, 0.0, 1.0);
        return falloff * falloff;
    }
    return 0.0;
}

@fragment
fn fs_rtao_trace(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let hpx = clamp(vec2<i32>(clip.xy), vec2<i32>(0), vec2<i32>(rtao.half_extent) - vec2<i32>(1));
    let fpx = clamp(hpx * 2 + vec2<i32>(1), vec2<i32>(0), vec2<i32>(rtao.full_extent) - vec2<i32>(1));
    let depth = textureLoad(scene_depth, fpx, 0);
    if depth >= 1.0 {
        return vec4<f32>(1.0, 1.0, 1.0, 1.0);
    }

    let pos = reconstruct_world(fpx, depth);
    let aux = textureLoad(scene_aux, fpx, 0);
    let n = normalize(aux.xyz * 2.0 - vec3<f32>(1.0));
    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.92);
    let tangent = normalize(cross(up, n));
    let bitangent = cross(n, tangent);
    let radius = max(rtao.params.x, 0.05);
    let bias = max(rtao.params.z, 0.002);
    let origin = pos + n * bias;
    let rays = max(rtao.rays, 2u);

    var rng = (u32(hpx.x) * 1973u) ^ (u32(hpx.y) * 9277u) ^ (rtao.frame_idx * 26699u + 3571u);
    var occ_sum = 0.0;

    for (var i = 0u; i < rays; i += 1u) {
        let u1 = (f32(i) + pcg_next(&rng)) / f32(rays);
        let u2 = pcg_next(&rng);
        let r = sqrt(u1);
        let phi = TWO_PI * u2;
        let lx = r * cos(phi);
        let ly = r * sin(phi);
        let lz = sqrt(max(1.0 - u1, 0.0));
        let dir = normalize(tangent * lx + bitangent * ly + n * lz);
        occ_sum += trace_ao_hit(origin, dir, bias, radius);
    }

    let raw_ao = clamp(1.0 - (occ_sum / f32(rays)) * rtao.params.y, 0.08, 1.0);
    var ao = raw_ao;
    if rtao.params.w > 0.5 {
        let prev = textureLoad(prev_ao, hpx, 0).r;
        ao = mix(prev, raw_ao, 0.25);
    }
    return vec4<f32>(ao, ao, ao, 1.0);
}
"#;

const RTAO_COMP_WGSL: &str = r#"
struct RtaoUniforms {
    inv_view_proj: mat4x4<f32>,
    full_extent: vec2<u32>,
    half_extent: vec2<u32>,
    depth_range: vec2<f32>,
    rays: u32,
    frame_idx: u32,
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> comp_rtao: RtaoUniforms;
@group(0) @binding(1) var comp_depth: texture_depth_2d;
@group(0) @binding(2) var comp_aux: texture_2d<f32>;
@group(0) @binding(3) var comp_albedo: texture_2d<f32>;
@group(0) @binding(4) var comp_ao_tex: texture_2d<f32>;

@vertex
fn vs_rtao(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    let x = select(-1.0, 3.0, idx == 1u);
    let y = select(-1.0, 3.0, idx == 2u);
    return vec4<f32>(x, y, 0.0, 1.0);
}

fn lin_depth(d: f32) -> f32 {
    let n = comp_rtao.depth_range.x;
    let f = comp_rtao.depth_range.y;
    return n * f / max(f - d * (f - n), 1.0e-5);
}

// Jimenez (2016) Multi-Bounce Colored AO approximation: keeps crevices richly colored instead of dull gray.
fn multi_bounce_ao(ao: f32, albedo: vec3<f32>) -> vec3<f32> {
    let a =  2.0404 * albedo - vec3<f32>(0.3324);
    let b = -4.7951 * albedo + vec3<f32>(0.6417);
    let c =  2.7552 * albedo + vec3<f32>(0.6903);
    return clamp(vec3<f32>(ao) * ((vec3<f32>(ao) * a + b) * vec3<f32>(ao) + c), vec3<f32>(0.12), vec3<f32>(1.0));
}

@fragment
fn fs_rtao_composite(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let fpx = clamp(vec2<i32>(clip.xy), vec2<i32>(0), vec2<i32>(comp_rtao.full_extent) - vec2<i32>(1));
    let cd = textureLoad(comp_depth, fpx, 0);
    if cd >= 1.0 {
        return vec4<f32>(1.0, 1.0, 1.0, 1.0);
    }
    let ce = lin_depth(cd);
    let cn = normalize(textureLoad(comp_aux, fpx, 0).xyz * 2.0 - vec3<f32>(1.0));
    let albedo = clamp(textureLoad(comp_albedo, fpx, 0).rgb, vec3<f32>(0.0), vec3<f32>(1.0));

    let hc = clamp(fpx / 2, vec2<i32>(0), vec2<i32>(comp_rtao.half_extent) - vec2<i32>(1));
    let hmax = vec2<i32>(comp_rtao.half_extent) - vec2<i32>(1);

    var ao_sum = 0.0;
    var w_sum = 0.0;
    for (var dy = -1; dy <= 1; dy += 1) {
        for (var dx = -1; dx <= 1; dx += 1) {
            let hp = clamp(hc + vec2<i32>(dx, dy), vec2<i32>(0), hmax);
            let tf = clamp(hp * 2 + vec2<i32>(1), vec2<i32>(0), vec2<i32>(comp_rtao.full_extent) - vec2<i32>(1));
            let td = textureLoad(comp_depth, tf, 0);
            if td >= 1.0 { continue; }
            let te = lin_depth(td);
            let tn = normalize(textureLoad(comp_aux, tf, 0).xyz * 2.0 - vec3<f32>(1.0));
            let dz = abs(te - ce) / max(ce * 0.06, 0.08);
            let nd = max(dot(cn, tn), 0.0);
            let nw = nd * nd * nd * nd;
            let w = nw * exp(-dz * dz) + 1.0e-5;
            ao_sum += textureLoad(comp_ao_tex, hp, 0).r * w;
            w_sum += w;
        }
    }
    let ao = clamp(ao_sum / max(w_sum, 1.0e-4), 0.12, 1.0);
    let ao_rgb = multi_bounce_ao(ao, albedo);
    // Multiplicative blend into HDR buffer (src_factor = DstColor, dst_factor = Zero -> dst = dst * ao_rgb)
    // Blend gently (72% contact weight) so direct sunlight isn't over-darkened while crevices pop sharply!
    let mod_rgb = mix(vec3<f32>(1.0), ao_rgb, 0.72);
    return vec4<f32>(mod_rgb, 1.0);
}
"#;

pub(crate) struct RtaoPass {
    full_width: u32,
    full_height: u32,
    half_width: u32,
    half_height: u32,
    uniform_buf: wgpu::Buffer,
    _ao_tex: [wgpu::Texture; 2],
    ao_view: [wgpu::TextureView; 2],
    read_slot: usize,
    history_valid: bool,
    frame_idx: u32,
    trace_bgl: wgpu::BindGroupLayout,
    trace_bg: [wgpu::BindGroup; 2],
    comp_bgl: wgpu::BindGroupLayout,
    comp_bg: [wgpu::BindGroup; 2],
    trace_pipeline: wgpu::RenderPipeline,
    comp_pipeline: wgpu::RenderPipeline,
}

fn create_ao_tex(device: &wgpu::Device, w: u32, h: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-rtao-half"),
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

fn create_trace_bgs(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    depth_view: &wgpu::TextureView,
    aux_view: &wgpu::TextureView,
    ao_views: &[wgpu::TextureView; 2],
) -> [wgpu::BindGroup; 2] {
    std::array::from_fn(|slot| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-rtao-trace-bg"),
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
                    resource: wgpu::BindingResource::TextureView(aux_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&ao_views[slot]),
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
    aux_view: &wgpu::TextureView,
    albedo_view: &wgpu::TextureView,
    ao_views: &[wgpu::TextureView; 2],
) -> [wgpu::BindGroup; 2] {
    std::array::from_fn(|slot| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-rtao-comp-bg"),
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
                    resource: wgpu::BindingResource::TextureView(aux_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(albedo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&ao_views[slot]),
                },
            ],
        })
    })
}

impl RtaoPass {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        full_width: u32,
        full_height: u32,
        ray_shadows_bgl: &wgpu::BindGroupLayout,
        depth_view: &wgpu::TextureView,
        aux_view: &wgpu::TextureView,
        albedo_view: &wgpu::TextureView,
    ) -> Self {
        let half_width = full_width.div_ceil(2).max(1);
        let half_height = full_height.div_ceil(2).max(1);
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-rtao-uniforms"),
            size: std::mem::size_of::<RtaoUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (t0, v0) = create_ao_tex(device, half_width, half_height);
        let (t1, v1) = create_ao_tex(device, half_width, half_height);
        let ao_view = [v0, v1];

        let trace_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-rtao-trace-bgl"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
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
            label: Some("aether-rtao-comp-bgl"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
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

        let trace_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-rtao-trace-wgsl"),
            source: wgpu::ShaderSource::Wgsl(RTAO_TRACE_WGSL.into()),
        });
        let comp_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-rtao-comp-wgsl"),
            source: wgpu::ShaderSource::Wgsl(RTAO_COMP_WGSL.into()),
        });

        let trace_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-rtao-trace-pl"),
            bind_group_layouts: &[Some(&trace_bgl), Some(ray_shadows_bgl)],
            immediate_size: 0,
        });
        let trace_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-rtao-trace-pipe"),
            layout: Some(&trace_pl),
            vertex: wgpu::VertexState {
                module: &trace_shader,
                entry_point: Some("vs_rtao"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &trace_shader,
                entry_point: Some("fs_rtao_trace"),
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
            label: Some("aether-rtao-comp-pl"),
            bind_group_layouts: &[Some(&comp_bgl)],
            immediate_size: 0,
        });
        let comp_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-rtao-comp-pipe"),
            layout: Some(&comp_pl),
            vertex: wgpu::VertexState {
                module: &comp_shader,
                entry_point: Some("vs_rtao"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &comp_shader,
                entry_point: Some("fs_rtao_composite"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::Dst,
                            dst_factor: wgpu::BlendFactor::Zero,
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

        let trace_bg = create_trace_bgs(device, &trace_bgl, &uniform_buf, depth_view, aux_view, &ao_view);
        let comp_bg = create_comp_bgs(device, &comp_bgl, &uniform_buf, depth_view, aux_view, albedo_view, &ao_view);

        Self {
            full_width,
            full_height,
            half_width,
            half_height,
            uniform_buf,
            _ao_tex: [t0, t1],
            ao_view,
            read_slot: 0,
            history_valid: false,
            frame_idx: 0,
            trace_bgl,
            trace_bg,
            comp_bgl,
            comp_bg,
            trace_pipeline,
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
        aux_view: &wgpu::TextureView,
        albedo_view: &wgpu::TextureView,
    ) {
        self.full_width = full_width;
        self.full_height = full_height;
        self.half_width = full_width.div_ceil(2).max(1);
        self.half_height = full_height.div_ceil(2).max(1);
        let (t0, v0) = create_ao_tex(device, self.half_width, self.half_height);
        let (t1, v1) = create_ao_tex(device, self.half_width, self.half_height);
        self._ao_tex = [t0, t1];
        self.ao_view = [v0, v1];
        self.history_valid = false;
        self.trace_bg = create_trace_bgs(device, &self.trace_bgl, &self.uniform_buf, depth_view, aux_view, &self.ao_view);
        self.comp_bg = create_comp_bgs(device, &self.comp_bgl, &self.uniform_buf, depth_view, aux_view, albedo_view, &self.ao_view);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        cfg: &RtaoConfig,
        inv_view_proj: Mat4,
        depth_range: [f32; 2],
        ray_shadows_bg: &wgpu::BindGroup,
        hdr_target: &wgpu::TextureView,
    ) {
        self.frame_idx = self.frame_idx.wrapping_add(1);
        let read = self.read_slot;
        let write = 1 - read;
        let u = RtaoUniforms {
            inv_view_proj: inv_view_proj.to_cols_array_2d(),
            full_extent: [self.full_width, self.full_height],
            half_extent: [self.half_width, self.half_height],
            depth_range,
            rays: cfg.rays_per_pixel.clamp(2, 16),
            frame_idx: self.frame_idx,
            params: [
                cfg.radius_m.clamp(0.05, 5.0),
                cfg.intensity.clamp(0.0, 2.5),
                cfg.bias_m.clamp(0.002, 0.08),
                if self.history_valid { 1.0 } else { 0.0 },
            ],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&u));

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-rtao-trace"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.ao_view[write],
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.trace_pipeline);
            pass.set_bind_group(0, &self.trace_bg[read], &[]);
            pass.set_bind_group(1, ray_shadows_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-rtao-composite"),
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
