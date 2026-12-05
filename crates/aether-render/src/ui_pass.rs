//! GPU 2D UI & MTSDF (Multi-channel Signed Distance Field) text render pass for `aether-render`.
//!
//! Renders [`aether_core::ui_runtime::UiDrawList`] directly over any 3D swapchain or offscreen
//! `wgpu::TextureView` at any resolution and DPI scale:
//! - Mode 0: Anti-aliased SDF rounded rectangles with fill, border, and corner radius
//! - Mode 1: Crisp MTSDF text (`median(r, g, b)` with `fwidth`-scaled `screen_px_range`)
//! - Mode 2: Textured images and 9-slice panels
//! - Mode 3: Anti-aliased radial arcs / progress rings / radial wheel wedges

use crate::pso::PsoDeviceExt;
use aether_core::ui_font::GlyphAtlas;
use aether_core::ui_runtime::UiDrawList;
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use std::collections::HashMap;
use std::time::Instant;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct UiUniformsGpu {
    viewport_size: [f32; 2],
    atlas_size: [f32; 2],
    px_range: f32,
    dpi_scale: f32,
    _pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct UiQuadGpu {
    rect: [f32; 4],
    uv_rect: [f32; 4],
    color: [f32; 4],
    border_color: [f32; 4],
    params: [f32; 4],
    extra: [f32; 4],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UiPassMetrics {
    pub draw_calls: u32,
    pub quad_count: u32,
    pub text_runs: u32,
    pub cpu_ms: f64,
    pub gpu_ms: Option<f64>,
    pub total_ms: f64,
}

const UI_PASS_WGSL: &str = r#"
struct Uniforms {
    viewport_size: vec2<f32>,
    atlas_size: vec2<f32>,
    px_range: f32,
    dpi_scale: f32,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var atlas_tex: texture_2d<f32>;
@group(0) @binding(2) var image_tex: texture_2d<f32>;
@group(0) @binding(3) var ui_sampler: sampler;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) local_px: vec2<f32>,
    @location(1) size_px: vec2<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) border_color: vec4<f32>,
    @location(5) params: vec4<f32>,
    @location(6) extra: vec4<f32>,
};

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0, 0.0, 0.0)), vec3<f32>(2.2, 2.2, 2.2));
}

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    @location(0) rect: vec4<f32>,
    @location(1) uv_rect: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) border_color: vec4<f32>,
    @location(4) params: vec4<f32>,
    @location(5) extra: vec4<f32>,
) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let c = corners[vid];
    let pos_px = rect.xy + c * rect.zw;
    let ndc_x = (pos_px.x / max(u.viewport_size.x, 1.0)) * 2.0 - 1.0;
    let ndc_y = 1.0 - (pos_px.y / max(u.viewport_size.y, 1.0)) * 2.0;

    var out: VsOut;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.local_px = c * rect.zw;
    out.size_px = rect.zw;
    out.uv = mix(uv_rect.xy, uv_rect.zw, c);
    out.color = vec4<f32>(srgb_to_linear(color.rgb), color.a);
    out.border_color = vec4<f32>(srgb_to_linear(border_color.rgb), border_color.a);
    out.params = params;
    out.extra = extra;
    return out;
}

fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r, r);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn median3(r: f32, g: f32, b: f32) -> f32 {
    return max(min(r, g), min(max(r, g), b));
}

fn remap_9slice(px: f32, size: f32, b0: f32, b1: f32) -> f32 {
    if (b0 + b1 <= 0.001 || size <= 0.001) {
        return clamp(px / max(size, 1.0), 0.0, 1.0);
    }
    let scale = min(1.0, size / (b0 + b1));
    let bl = b0 * scale;
    let br = b1 * scale;
    if (px < bl) {
        return (px / max(bl, 1e-4)) * 0.25;
    } else if (px > size - br) {
        return 0.75 + ((px - (size - br)) / max(br, 1e-4)) * 0.25;
    } else {
        return 0.25 + ((px - bl) / max(size - bl - br, 1e-4)) * 0.5;
    }
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let mode = i32(round(in.params.z));
    // Sample both textures unconditionally in uniform control flow for WGSL derivative rules.
    let msd = textureSample(atlas_tex, ui_sampler, in.uv);
    let img_uv = vec2<f32>(
        remap_9slice(in.local_px.x, in.size_px.x, in.params.x, in.params.w),
        remap_9slice(in.local_px.y, in.size_px.y, in.params.y, in.extra.x),
    );
    let img_sample = textureSample(image_tex, ui_sampler, mix(in.uv, img_uv, select(0.0, 1.0, in.params.x + in.params.y + in.params.w + in.extra.x > 0.01)));
    let uv_deriv = fwidth(in.uv) * u.atlas_size;

    if (mode == 1) {
        // Mode 1: MTSDF sharp text
        let sd = median3(msd.r, msd.g, msd.b);
        let screen_px_range = max(in.params.x / max(max(uv_deriv.x, uv_deriv.y), 0.001), 1.0);
        let screen_px_dist = screen_px_range * (sd - 0.5);
        let alpha = clamp(screen_px_dist + 0.5, 0.0, 1.0);
        if (alpha <= 0.002) {
            discard;
        }
        return vec4<f32>(in.color.rgb, in.color.a * alpha);
    }

    if (mode == 2) {
        // Mode 2: Textured image / 9-slice panel
        let col = img_sample * in.color;
        if (col.a <= 0.002) {
            discard;
        }
        return col;
    }

    if (mode == 3) {
        // Mode 3: Anti-aliased radial arc / progress ring / radial wedge
        let half_sz = max(in.size_px * 0.5, vec2<f32>(1.0, 1.0));
        let p = (in.local_px - half_sz) / min(half_sz.x, half_sz.y);
        let r = length(p);
        let inner = in.params.w;
        let aa = max(1.5 / min(half_sz.x, half_sz.y), 0.005);
        let ring_alpha = smoothstep(inner - aa, inner + aa, r) * (1.0 - smoothstep(1.0 - aa, 1.0 + aa, r));
        if (ring_alpha <= 0.002) {
            discard;
        }
        let ang = atan2(p.y, p.x);
        let two_pi = 6.28318530718;
        var rel = (ang - in.params.x) % two_pi;
        if (rel < 0.0) {
            rel = rel + two_pi;
        }
        let sweep = max(abs(in.params.y), 0.001);
        let fill_end = sweep * clamp(in.extra.x, 0.0, 1.0);
        if (rel <= fill_end) {
            return vec4<f32>(in.color.rgb, in.color.a * ring_alpha);
        } else if (rel <= sweep && in.border_color.a > 0.001) {
            return vec4<f32>(in.border_color.rgb, in.border_color.a * ring_alpha);
        }
        discard;
    }

    // Mode 0: Anti-aliased SDF rounded rectangle with border
    let half_sz = in.size_px * 0.5;
    let radius = min(in.params.x, min(half_sz.x, half_sz.y));
    let bw = max(in.params.y, 0.0);
    let d = sd_rounded_box(in.local_px - half_sz, half_sz, radius);
    let outer_alpha = 1.0 - smoothstep(-0.75, 0.75, d);
    if (outer_alpha <= 0.002) {
        discard;
    }
    if (bw > 0.01 && in.border_color.a > 0.001) {
        let inner_mask = 1.0 - smoothstep(-bw - 0.75, -bw + 0.75, d);
        let col = mix(in.border_color, in.color, inner_mask);
        return vec4<f32>(col.rgb, col.a * outer_alpha);
    }
    return vec4<f32>(in.color.rgb, in.color.a * outer_alpha);
}
"#;

pub struct UiRenderPass {
    shader: wgpu::ShaderModule,
    bgl: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    uniform_buf: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
    instance_cap: usize,
    atlas_tex: wgpu::Texture,
    atlas_view: wgpu::TextureView,
    atlas_size: (u32, u32),
    atlas_version: u64,
    image_tex: wgpu::Texture,
    image_view: wgpu::TextureView,
    image_size: (u32, u32),
    sampler: wgpu::Sampler,
    bind_group: wgpu::BindGroup,
    ts_query_set: Option<wgpu::QuerySet>,
    ts_resolve_buf: Option<wgpu::Buffer>,
    ts_readback_buf: Option<wgpu::Buffer>,
}

impl UiRenderPass {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether_ui_pass_wgsl"),
            source: wgpu::ShaderSource::Wgsl(UI_PASS_WGSL.into()),
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether_ui_bgl"),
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
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether_ui_pipeline_layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether_ui_uniforms"),
            size: std::mem::size_of::<UiUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let instance_cap = 2048usize;
        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether_ui_instances"),
            size: (instance_cap * std::mem::size_of::<UiQuadGpu>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let (atlas_tex, atlas_view) = create_rgba_tex(device, queue, 4, 4, &[0u8; 64], "aether_ui_atlas", false);
        let (image_tex, image_view) = create_rgba_tex(device, queue, 2, 2, &[255u8; 16], "aether_ui_image", true);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether_ui_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let bind_group = make_bind_group(device, &bgl, &uniform_buf, &atlas_view, &image_view, &sampler);

        let (ts_query_set, ts_resolve_buf, ts_readback_buf) =
            if device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
                let qs = device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("aether_ui_ts_queries"),
                    ty: wgpu::QueryType::Timestamp,
                    count: 2,
                });
                let resolve = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("aether_ui_ts_resolve"),
                    size: 16,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                });
                let readback = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("aether_ui_ts_readback"),
                    size: 16,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                (Some(qs), Some(resolve), Some(readback))
            } else {
                (None, None, None)
            };

        Self {
            shader,
            bgl,
            pipeline_layout,
            pipelines: HashMap::new(),
            uniform_buf,
            instance_buf,
            instance_cap,
            atlas_tex,
            atlas_view,
            atlas_size: (4, 4),
            atlas_version: 0,
            image_tex,
            image_view,
            image_size: (2, 2),
            sampler,
            bind_group,
            ts_query_set,
            ts_resolve_buf,
            ts_readback_buf,
        }
    }

    fn ensure_pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        if self.pipelines.contains_key(&format) {
            return;
        }
        let pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether_ui_pipeline"),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<UiQuadGpu>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x4,
                        1 => Float32x4,
                        2 => Float32x4,
                        3 => Float32x4,
                        4 => Float32x4,
                        5 => Float32x4,
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.insert(format, pipeline);
    }

    fn sync_atlas(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, atlas: &GlyphAtlas) {
        if self.atlas_version == atlas.version()
            && self.atlas_size == (atlas.width, atlas.height)
        {
            return;
        }
        if self.atlas_size != (atlas.width, atlas.height) {
            let (tex, view) = create_rgba_tex(
                device,
                queue,
                atlas.width,
                atlas.height,
                &atlas.pixels,
                "aether_ui_mtsdf_atlas",
                false,
            );
            self.atlas_tex = tex;
            self.atlas_view = view;
            self.atlas_size = (atlas.width, atlas.height);
            self.bind_group = make_bind_group(
                device,
                &self.bgl,
                &self.uniform_buf,
                &self.atlas_view,
                &self.image_view,
                &self.sampler,
            );
        } else {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.atlas_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &atlas.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(atlas.width * 4),
                    rows_per_image: Some(atlas.height),
                },
                wgpu::Extent3d {
                    width: atlas.width,
                    height: atlas.height,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.atlas_version = atlas.version();
    }

    /// Upload an RGBA8 image/backdrop texture for Mode 2 rendering.
    pub fn upload_image_rgba(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        if width == 0 || height == 0 || rgba.len() < (width * height * 4) as usize {
            return;
        }
        if self.image_size != (width, height) {
            let (tex, view) = create_rgba_tex(device, queue, width, height, rgba, "aether_ui_image", true);
            self.image_tex = tex;
            self.image_view = view;
            self.image_size = (width, height);
            self.bind_group = make_bind_group(
                device,
                &self.bgl,
                &self.uniform_buf,
                &self.atlas_view,
                &self.image_view,
                &self.sampler,
            );
        } else {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.image_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    /// Render `draw_list` onto `target_view` (over existing 3D frame when `clear` is `None`).
    #[allow(clippy::too_many_arguments)]
    pub fn render_to_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        dpi_scale: f32,
        clear: Option<wgpu::Color>,
        atlas: &GlyphAtlas,
        draw_list: &UiDrawList,
    ) -> UiPassMetrics {
        let t0 = Instant::now();
        self.ensure_pipeline(device, format);
        self.sync_atlas(device, queue, atlas);

        let uniforms = UiUniformsGpu {
            viewport_size: [width.max(1) as f32, height.max(1) as f32],
            atlas_size: [atlas.width as f32, atlas.height as f32],
            px_range: atlas.px_range,
            dpi_scale: dpi_scale.max(0.5),
            _pad: [0.0; 2],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&uniforms));

        let gpu_quads: Vec<UiQuadGpu> = draw_list
            .quads
            .iter()
            .map(|q| UiQuadGpu {
                rect: q.rect,
                uv_rect: q.uv_rect,
                color: q.color,
                border_color: q.border_color,
                params: q.params,
                extra: q.extra,
            })
            .collect();

        if gpu_quads.len() > self.instance_cap {
            self.instance_cap = gpu_quads.len().next_power_of_two();
            self.instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether_ui_instances"),
                size: (self.instance_cap * std::mem::size_of::<UiQuadGpu>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !gpu_quads.is_empty() {
            queue.write_buffer(&self.instance_buf, 0, cast_slice(&gpu_quads));
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether_ui_encoder"),
        });
        let load = match clear {
            Some(c) => wgpu::LoadOp::Clear(c),
            None => wgpu::LoadOp::Load,
        };
        let mut draw_calls = 0u32;
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether_ui_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !gpu_quads.is_empty() {
                let pipeline = self.pipelines.get(&format).expect("ui pipeline cached");
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, self.instance_buf.slice(..));
                for batch in &draw_list.batches {
                    if let Some(c) = batch.clip {
                        let cx = c[0].min(width);
                        let cy = c[1].min(height);
                        let cw = c[2].min(width.saturating_sub(cx));
                        let ch = c[3].min(height.saturating_sub(cy));
                        if cw == 0 || ch == 0 {
                            continue;
                        }
                        pass.set_scissor_rect(cx, cy, cw, ch);
                    } else {
                        pass.set_scissor_rect(0, 0, width.max(1), height.max(1));
                    }
                    pass.draw(0..6, batch.range.clone());
                    draw_calls += 1;
                }
            }
        }
        queue.submit(Some(encoder.finish()));
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        UiPassMetrics {
            draw_calls,
            quad_count: gpu_quads.len() as u32,
            text_runs: draw_list.text_runs as u32,
            cpu_ms: elapsed_ms,
            gpu_ms: None,
            total_ms: elapsed_ms,
        }
    }

    /// Render `draw_list` onto `target_view` with hardware GPU timestamp queries (when supported by
    /// the device) and synchronously resolve exact GPU pass duration in milliseconds.
    #[allow(clippy::too_many_arguments)]
    pub fn measure_gpu_pass_ms(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        dpi_scale: f32,
        clear: Option<wgpu::Color>,
        atlas: &GlyphAtlas,
        draw_list: &UiDrawList,
    ) -> UiPassMetrics {
        let t0 = Instant::now();
        self.ensure_pipeline(device, format);
        self.sync_atlas(device, queue, atlas);

        let uniforms = UiUniformsGpu {
            viewport_size: [width.max(1) as f32, height.max(1) as f32],
            atlas_size: [atlas.width as f32, atlas.height as f32],
            px_range: atlas.px_range,
            dpi_scale: dpi_scale.max(0.5),
            _pad: [0.0; 2],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&uniforms));

        let gpu_quads: Vec<UiQuadGpu> = draw_list
            .quads
            .iter()
            .map(|q| UiQuadGpu {
                rect: q.rect,
                uv_rect: q.uv_rect,
                color: q.color,
                border_color: q.border_color,
                params: q.params,
                extra: q.extra,
            })
            .collect();

        if gpu_quads.len() > self.instance_cap {
            self.instance_cap = gpu_quads.len().next_power_of_two();
            self.instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether_ui_instances"),
                size: (self.instance_cap * std::mem::size_of::<UiQuadGpu>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !gpu_quads.is_empty() {
            queue.write_buffer(&self.instance_buf, 0, cast_slice(&gpu_quads));
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether_ui_timed_encoder"),
        });
        let load = match clear {
            Some(c) => wgpu::LoadOp::Clear(c),
            None => wgpu::LoadOp::Load,
        };
        let ts_writes = self
            .ts_query_set
            .as_ref()
            .map(|qs| wgpu::RenderPassTimestampWrites {
                query_set: qs,
                beginning_of_pass_write_index: Some(0),
                end_of_pass_write_index: Some(1),
            });

        let mut draw_calls = 0u32;
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether_ui_timed_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: ts_writes,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !gpu_quads.is_empty() {
                let pipeline = self.pipelines.get(&format).expect("ui pipeline cached");
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, self.instance_buf.slice(..));
                for batch in &draw_list.batches {
                    if let Some(c) = batch.clip {
                        let cx = c[0].min(width);
                        let cy = c[1].min(height);
                        let cw = c[2].min(width.saturating_sub(cx));
                        let ch = c[3].min(height.saturating_sub(cy));
                        if cw == 0 || ch == 0 {
                            continue;
                        }
                        pass.set_scissor_rect(cx, cy, cw, ch);
                    } else {
                        pass.set_scissor_rect(0, 0, width.max(1), height.max(1));
                    }
                    pass.draw(0..6, batch.range.clone());
                    draw_calls += 1;
                }
            }
        }

        if let (Some(qs), Some(res_buf), Some(read_buf)) = (
            &self.ts_query_set,
            &self.ts_resolve_buf,
            &self.ts_readback_buf,
        ) {
            encoder.resolve_query_set(qs, 0..2, res_buf, 0);
            encoder.copy_buffer_to_buffer(res_buf, 0, read_buf, 0, 16);
        }

        queue.submit(Some(encoder.finish()));
        let cpu_submit_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let gpu_ms = if let Some(read_buf) = &self.ts_readback_buf {
            let slice = read_buf.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(5)),
            });
            let measured = if rx.recv().ok().and_then(|r| r.ok()).is_some() {
                if let Ok(view) = slice.get_mapped_range() {
                    if view.len() >= 16 {
                        let start = u64::from_le_bytes(view[0..8].try_into().unwrap_or([0; 8]));
                        let end = u64::from_le_bytes(view[8..16].try_into().unwrap_or([0; 8]));
                        let period_ns = f64::from(queue.get_timestamp_period());
                        if end >= start && period_ns.is_finite() && period_ns > 0.0 {
                            Some(((end - start) as f64 * period_ns) / 1_000_000.0)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            read_buf.unmap();
            measured
        } else {
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(5)),
            });
            None
        };

        UiPassMetrics {
            draw_calls,
            quad_count: gpu_quads.len() as u32,
            text_runs: draw_list.text_runs as u32,
            cpu_ms: cpu_submit_ms,
            gpu_ms,
            total_ms: t0.elapsed().as_secs_f64() * 1000.0,
        }
    }

    /// Render UI (optionally composited over an RGBA8 3D backdrop) on GPU and read back RGBA8 pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn render_offscreen_rgba(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        dpi_scale: f32,
        backdrop_rgba: Option<&[u8]>,
        clear_color: wgpu::Color,
        atlas: &GlyphAtlas,
        draw_list: &UiDrawList,
    ) -> Result<(Vec<u8>, UiPassMetrics), String> {
        let w = width.max(1);
        let h = height.max(1);
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether_ui_offscreen_target"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());

        let t0 = Instant::now();
        let mut combined = UiDrawList::default();
        if let Some(bg) = backdrop_rgba {
            if bg.len() >= (w * h * 4) as usize {
                self.upload_image_rgba(device, queue, w, h, bg);
                combined.push_nineslice(
                    [0.0, 0.0, w as f32, h as f32],
                    [1.0, 1.0, 1.0, 1.0],
                    [0.0; 4],
                    [0.0, 0.0, 1.0, 1.0],
                );
            }
        }
        for batch in &draw_list.batches {
            combined.set_clip(batch.clip);
            for qi in batch.range.clone() {
                if let Some(&q) = draw_list.quads.get(qi as usize) {
                    combined.push_quad(q);
                }
            }
        }
        combined.text_runs = draw_list.text_runs;

        let mut metrics = self.render_to_view(
            device,
            queue,
            &view,
            format,
            w,
            h,
            dpi_scale,
            Some(clear_color),
            atlas,
            &combined,
        );

        // Read back texture to CPU RGBA8
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let unpadded_bpr = w * 4;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether_ui_readback"),
            size: u64::from(padded_bpr) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        });
        rx.recv()
            .map_err(|e| format!("GPU readback channel failed: {e}"))?
            .map_err(|e| format!("GPU readback map failed: {e}"))?;

        let data = slice
            .get_mapped_range()
            .map_err(|e| format!("GPU readback get_mapped_range failed: {e}"))?;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h as usize {
            let start = row * padded_bpr as usize;
            rgba.extend_from_slice(&data[start..start + unpadded_bpr as usize]);
        }
        drop(data);
        readback.unmap();

        metrics.total_ms = t0.elapsed().as_secs_f64() * 1000.0;
        Ok((rgba, metrics))
    }
}

fn create_rgba_tex(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    rgba: &[u8],
    label: &str,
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
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    if rgba.len() >= (width * height * 4) as usize {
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
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }
    let view = tex.create_view(&Default::default());
    (tex, view)
}

fn make_bind_group(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    atlas_view: &wgpu::TextureView,
    image_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether_ui_bg"),
        layout: bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(atlas_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(image_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

// ============================================================================
// Compressed Standard RGBA8 PNG Encoder (via workspace `png` crate)
// ============================================================================

/// Encode RGBA8 pixels into a compressed standard PNG byte buffer using zlib compression
/// and adaptive scanline filtering.
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let w = width.max(1);
    let h = height.max(1);
    let expected = (w as usize) * (h as usize) * 4;
    let mut padded;
    let pixels: &[u8] = if rgba.len() >= expected {
        &rgba[..expected]
    } else {
        padded = vec![0u8; expected];
        padded[..rgba.len()].copy_from_slice(rgba);
        &padded
    };

    let mut out = Vec::with_capacity(expected / 8 + 1024);
    {
        let mut encoder = png::Encoder::new(&mut out, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Default);
        encoder.set_adaptive_filter(png::AdaptiveFilterType::Adaptive);
        if let Ok(mut writer) = encoder.write_header() {
            let _ = writer.write_image_data(pixels);
        }
    }
    out
}

// ============================================================================
// GPU Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::ui_font::{FontStack, TextAlign};
    use aether_core::ui_widgets::{emit_hud_overlay, HudState};
    use aether_core::ui_runtime::UiTheme;

    #[test]
    fn gpu_ui_pass_renders_hud_and_mtsdf_text_at_1080p_and_4k() {
        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(wgpu::Backends::all()));
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .ok() else {
            eprintln!("SKIPPED: no GPU adapter available");
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("request_device must succeed when adapter exists");

        let fonts = FontStack::with_system_defaults();
        let mut atlas = GlyphAtlas::default();
        let hud = HudState::default();
        let theme = UiTheme::default();
        let mut pass = UiRenderPass::new(&device, &queue);

        for (w, h) in [(1920u32, 1080u32), (3840u32, 2160u32)] {
            let mut dl = UiDrawList::default();
            emit_hud_overlay(&hud, &theme, w as f32, h as f32, 1.0, &fonts, &mut atlas, &mut dl);
            dl.push_text(
                &fonts,
                &mut atlas,
                80.0,
                160.0,
                48.0 * (h as f32 / 1080.0),
                [0.95, 0.96, 0.98, 1.0],
                "AETHER UI 24/80 | Привет | 中文",
                None,
                Some(1),
                TextAlign::Left,
            );
            let (rgba, metrics) = pass
                .render_offscreen_rgba(
                    &device,
                    &queue,
                    w,
                    h,
                    1.0,
                    None,
                    wgpu::Color { r: 0.04, g: 0.05, b: 0.06, a: 1.0 },
                    &atlas,
                    &dl,
                )
                .expect("GPU UI render must succeed");

            assert_eq!(rgba.len(), (w * h * 4) as usize);
            assert!(metrics.quad_count > 20);
            let bright_pixels = rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[0] > 160 || px[1] > 160 || px[2] > 160)
                .count();
            assert!(
                bright_pixels > 500,
                "rendered UI at {w}x{h} must have crisp bright text/HUD pixels, got {bright_pixels}"
            );
            let png = encode_rgba_png(w, h, &rgba);
            assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        }
    }
}
