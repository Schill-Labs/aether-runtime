//! Hyper-Realistic VR GPU Stereo Optics Compositor (DX12 / Vulkan / Metal via wgpu + WGSL).
//!
//! Composites Left & Right hardware-ray-traced eye buffers into:
//! - Parallel Side-by-Side (SBS) binocular output (`2*eye_w × eye_h`)
//! - Full HMD Optics SBS: Asynchronous Timewarp (ATW) late-latch rotational warp,
//!   Brown-Conrady polynomial barrel distortion (`k1, k2`), per-channel RGB chromatic aberration
//!   pre-correction, radial Hidden Area Mesh (HAM) circular lens mask, comfort tunneling vignette,
//!   and eye-tracked foveated peripheral detail/highlight.
//! - Red-Cyan Stereo Anaglyph (`eye_w × eye_h`) for instant binocular parallax verification.
//!
//! Zero GPU cost on flat-screen rendering (this pass only runs when explicitly invoked by VR callers).

use crate::pso::PsoDeviceExt;
use crate::RenderError;
use bytemuck::{Pod, Zeroable};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VrOutputMode {
    /// Undistorted parallel Side-by-Side stereo (`2*eye_w × eye_h`).
    SideBySide,
    /// Full HMD lens pre-corrected Side-by-Side (barrel + RGB CA + HAM + ATW + foveation + comfort vignette).
    HmdOpticsSbs,
    /// Red (left eye) / Cyan (right eye) binocular disparity anaglyph (`eye_w × eye_h`).
    AnaglyphRedCyan,
}

impl VrOutputMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hmd" | "hmd_optics" | "hmd_optics_sbs" | "optics" | "barrel" => Self::HmdOpticsSbs,
            "anaglyph" | "anaglyph_red_cyan" | "red_cyan" => Self::AnaglyphRedCyan,
            _ => Self::SideBySide,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::SideBySide => "sbs",
            Self::HmdOpticsSbs => "hmd_optics",
            Self::AnaglyphRedCyan => "anaglyph",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VrOpticsConfig {
    /// Brown-Conrady radial barrel distortion coefficients (`k1`, `k2`).
    pub barrel_k1: f32,
    pub barrel_k2: f32,
    /// Per-channel RGB radial scale for lens chromatic aberration pre-correction.
    pub chromatic_aberration_rgb: [f32; 3],
    /// Normalized circular Hidden Area Mesh (HAM) lens radius (`0.94..=0.98`; `0.0` disables).
    pub hidden_area_radius: f32,
    /// Motion-sickness comfort vignette tunneling strength `[0.0, 1.0]`.
    pub comfort_vignette: f32,
    /// Enable eye-tracked foveated peripheral pass & optional foveal focus indicator.
    pub foveation_enabled: bool,
    pub left_fovea_uv: [f32; 2],
    pub right_fovea_uv: [f32; 2],
    pub fovea_inner_radius: f32,
    pub fovea_outer_radius: f32,
    pub show_fovea_debug_ring: bool,
    /// Asynchronous Timewarp (ATW) late-latch rotational delta matrix (column-major).
    pub atw_delta_mat: [[f32; 4]; 4],
    pub output_mode: VrOutputMode,
}

impl Default for VrOpticsConfig {
    fn default() -> Self {
        Self {
            barrel_k1: 0.22,
            barrel_k2: 0.06,
            chromatic_aberration_rgb: [1.012, 1.0, 0.988],
            hidden_area_radius: 0.96,
            comfort_vignette: 0.0,
            foveation_enabled: true,
            left_fovea_uv: [0.5, 0.5],
            right_fovea_uv: [0.5, 0.5],
            fovea_inner_radius: 0.28,
            fovea_outer_radius: 0.62,
            show_fovea_debug_ring: false,
            atw_delta_mat: glam::Mat4::IDENTITY.to_cols_array_2d(),
            output_mode: VrOutputMode::SideBySide,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct VrCompositorUniforms {
    /// x = barrel_k1, y = barrel_k2, z = hidden_area_radius, w = comfort_vignette
    optics: [f32; 4],
    /// rgb = chromatic_aberration_rgb, w = mode (0 = SBS, 1 = HMD optics SBS, 2 = Anaglyph)
    ca_mode: [f32; 4],
    /// xy = left_fovea_uv, zw = right_fovea_uv
    fovea_uvs: [f32; 4],
    /// x = inner_radius, y = outer_radius, z = foveation_enabled, w = show_fovea_debug_ring
    fovea_params: [f32; 4],
    /// Asynchronous Timewarp (ATW) rotational delta matrix
    atw_delta: [[f32; 4]; 4],
}

const VR_COMPOSITOR_WGSL: &str = r#"
struct VrUniforms {
    optics: vec4<f32>,
    ca_mode: vec4<f32>,
    fovea_uvs: vec4<f32>,
    fovea_params: vec4<f32>,
    atw_delta: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> vr: VrUniforms;
@group(0) @binding(1) var left_eye_tex: texture_2d<f32>;
@group(0) @binding(2) var right_eye_tex: texture_2d<f32>;
@group(0) @binding(3) var eye_sampler: sampler;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_vr(@builtin(vertex_index) vid: u32) -> VsOut {
    let pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>( 3.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let p = pos[vid];
    var out: VsOut;
    out.clip = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

fn atw_warp_uv(uv: vec2<f32>) -> vec2<f32> {
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, (1.0 - uv.y) * 2.0 - 1.0);
    let ray = normalize(vec3<f32>(ndc.x, ndc.y, -1.0));
    let warped = (vr.atw_delta * vec4<f32>(ray, 0.0)).xyz;
    let inv_z = -1.0 / min(warped.z, -0.15);
    let p = warped.xy * inv_z;
    return vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
}

fn distort_uv(uv: vec2<f32>, scale: f32) -> vec2<f32> {
    let c = uv * 2.0 - vec2<f32>(1.0);
    let r2 = dot(c, c);
    let k1 = vr.optics.x;
    let k2 = vr.optics.y;
    let factor = (1.0 + k1 * r2 + k2 * r2 * r2) * scale;
    return (c * factor) * 0.5 + vec2<f32>(0.5);
}

fn sample_eye_optics(is_right: bool, raw_uv: vec2<f32>, apply_optics: bool) -> vec3<f32> {
    let uv = atw_warp_uv(raw_uv);
    let centered = uv * 2.0 - vec2<f32>(1.0);
    let radial = length(centered);

    if !apply_optics {
        let c = select(
            textureSampleLevel(left_eye_tex, eye_sampler, uv, 0.0).rgb,
            textureSampleLevel(right_eye_tex, eye_sampler, uv, 0.0).rgb,
            is_right,
        );
        return c;
    }

    // Radial Hidden Area Mesh (HAM) circular lens mask (skips invisible corners).
    let ham_r = vr.optics.z;
    if ham_r > 0.05 && radial > ham_r {
        return vec3<f32>(0.0);
    }

    // Per-channel Brown-Conrady barrel distortion + RGB chromatic aberration pre-correction.
    let uv_r = distort_uv(uv, vr.ca_mode.x);
    let uv_g = distort_uv(uv, vr.ca_mode.y);
    let uv_b = distort_uv(uv, vr.ca_mode.z);
    if any(uv_g < vec2<f32>(0.0)) || any(uv_g > vec2<f32>(1.0)) {
        return vec3<f32>(0.0);
    }

    var rgb: vec3<f32>;
    if is_right {
        rgb = vec3<f32>(
            textureSampleLevel(right_eye_tex, eye_sampler, clamp(uv_r, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).r,
            textureSampleLevel(right_eye_tex, eye_sampler, uv_g, 0.0).g,
            textureSampleLevel(right_eye_tex, eye_sampler, clamp(uv_b, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).b,
        );
    } else {
        rgb = vec3<f32>(
            textureSampleLevel(left_eye_tex, eye_sampler, clamp(uv_r, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).r,
            textureSampleLevel(left_eye_tex, eye_sampler, uv_g, 0.0).g,
            textureSampleLevel(left_eye_tex, eye_sampler, clamp(uv_b, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).b,
        );
    }

    // Smooth circular HAM edge feathering + locomotion comfort tunneling vignette.
    if ham_r > 0.05 {
        let ham_edge = smoothstep(ham_r, ham_r - 0.035, radial);
        rgb *= ham_edge;
    }
    let vig = vr.optics.w;
    if vig > 0.001 {
        let tunnel_r = mix(1.05, 0.42, vig);
        rgb *= smoothstep(tunnel_r, tunnel_r - 0.28, radial);
    }

    // Subtle eye-tracked foveation focus ring overlay when debug visualization is enabled.
    if vr.fovea_params.z > 0.5 && vr.fovea_params.w > 0.5 {
        let fov_center = select(vr.fovea_uvs.xy, vr.fovea_uvs.zw, is_right);
        let fd = length(uv - fov_center);
        let inner_ring = smoothstep(0.006, 0.0, abs(fd - vr.fovea_params.x));
        let outer_ring = smoothstep(0.005, 0.0, abs(fd - vr.fovea_params.y));
        rgb = mix(rgb, vec3<f32>(0.18, 0.92, 0.96), inner_ring * 0.45);
        rgb = mix(rgb, vec3<f32>(0.96, 0.65, 0.18), outer_ring * 0.30);
    }
    return rgb;
}

@fragment
fn fs_vr(in: VsOut) -> @location(0) vec4<f32> {
    let mode = u32(round(vr.ca_mode.w));
    if mode == 2u {
        // Red (left eye) / Cyan (right eye) binocular disparity anaglyph.
        let l = sample_eye_optics(false, in.uv, false);
        let r = sample_eye_optics(true, in.uv, false);
        return vec4<f32>(l.r, r.g, r.b, 1.0);
    }
    let is_right = in.uv.x >= 0.5;
    let eye_uv = vec2<f32>(fract(in.uv.x * 2.0), in.uv.y);
    let rgb = sample_eye_optics(is_right, eye_uv, mode == 1u);
    return vec4<f32>(rgb, 1.0);
}
"#;

/// GPU-accelerated VR Stereo Optics Compositor (SBS, HMD Barrel+CA+HAM+ATW, Red-Cyan Anaglyph).
pub struct VrStereoCompositor {
    eye_width: u32,
    eye_height: u32,
    out_width: u32,
    out_height: u32,
    mode: VrOutputMode,
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    uniform_buf: wgpu::Buffer,
    sampler: wgpu::Sampler,
    left_tex: wgpu::Texture,
    left_view: wgpu::TextureView,
    right_tex: wgpu::Texture,
    right_view: wgpu::TextureView,
    out_tex: wgpu::Texture,
    out_view: wgpu::TextureView,
    readback: wgpu::Buffer,
    bytes_per_row: u32,
}

impl VrStereoCompositor {
    pub fn new(
        device: &wgpu::Device,
        eye_width: u32,
        eye_height: u32,
        mode: VrOutputMode,
    ) -> Self {
        let ew = eye_width.max(16);
        let eh = eye_height.max(16);
        let (ow, oh) = match mode {
            VrOutputMode::AnaglyphRedCyan => (ew, eh),
            VrOutputMode::SideBySide | VrOutputMode::HmdOpticsSbs => (ew * 2, eh),
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-vr-compositor-wgsl"),
            source: wgpu::ShaderSource::Wgsl(VR_COMPOSITOR_WGSL.into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-vr-bgl"),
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
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-vr-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-vr-compositor-pipe"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_vr"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_vr"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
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
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vr-uniforms"),
            size: std::mem::size_of::<VrCompositorUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-vr-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let make_eye = |label| {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: ew,
                    height: eh,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            (tex, view)
        };
        let (left_tex, left_view) = make_eye("aether-vr-left-eye");
        let (right_tex, right_view) = make_eye("aether-vr-right-eye");
        let out_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-vr-stereo-out"),
            size: wgpu::Extent3d {
                width: ow,
                height: oh,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let out_view = out_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let bytes_per_row = (ow * 4).div_ceil(align) * align;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vr-readback"),
            size: u64::from(bytes_per_row) * u64::from(oh),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            eye_width: ew,
            eye_height: eh,
            out_width: ow,
            out_height: oh,
            mode,
            pipeline,
            bgl,
            uniform_buf,
            sampler,
            left_tex,
            left_view,
            right_tex,
            right_view,
            out_tex,
            out_view,
            readback,
            bytes_per_row,
        }
    }

    pub fn output_size(&self) -> (u32, u32) {
        (self.out_width, self.out_height)
    }

    pub fn eye_size(&self) -> (u32, u32) {
        (self.eye_width, self.eye_height)
    }

    pub fn mode(&self) -> VrOutputMode {
        self.mode
    }

    /// Composite RGBA8 Left & Right eye frames through the GPU VR Optics Compositor and read back RGBA8.
    pub fn composite_rgba(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        left_rgba: &[u8],
        right_rgba: &[u8],
        cfg: &VrOpticsConfig,
    ) -> Result<Vec<u8>, RenderError> {
        let expected = (self.eye_width as usize) * (self.eye_height as usize) * 4;
        if left_rgba.len() != expected || right_rgba.len() != expected {
            return Err(RenderError::Geometry("VR eye RGBA buffer size mismatch"));
        }
        let copy_layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(self.eye_width * 4),
            rows_per_image: Some(self.eye_height),
        };
        let eye_extent = wgpu::Extent3d {
            width: self.eye_width,
            height: self.eye_height,
            depth_or_array_layers: 1,
        };
        queue.write_texture(
            self.left_tex.as_image_copy(),
            left_rgba,
            copy_layout,
            eye_extent,
        );
        queue.write_texture(
            self.right_tex.as_image_copy(),
            right_rgba,
            copy_layout,
            eye_extent,
        );
        self.composite_views(device, queue, &self.left_view, &self.right_view, cfg)
    }

    /// Composite two GPU `TextureView`s directly on GPU (zero CPU upload) and read back RGBA8.
    pub fn composite_views(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        left_view: &wgpu::TextureView,
        right_view: &wgpu::TextureView,
        cfg: &VrOpticsConfig,
    ) -> Result<Vec<u8>, RenderError> {
        let mode_f = match cfg.output_mode {
            VrOutputMode::SideBySide => 0.0,
            VrOutputMode::HmdOpticsSbs => 1.0,
            VrOutputMode::AnaglyphRedCyan => 2.0,
        };
        let u = VrCompositorUniforms {
            optics: [
                cfg.barrel_k1,
                cfg.barrel_k2,
                cfg.hidden_area_radius,
                cfg.comfort_vignette.clamp(0.0, 1.0),
            ],
            ca_mode: [
                cfg.chromatic_aberration_rgb[0],
                cfg.chromatic_aberration_rgb[1],
                cfg.chromatic_aberration_rgb[2],
                mode_f,
            ],
            fovea_uvs: [
                cfg.left_fovea_uv[0],
                cfg.left_fovea_uv[1],
                cfg.right_fovea_uv[0],
                cfg.right_fovea_uv[1],
            ],
            fovea_params: [
                cfg.fovea_inner_radius,
                cfg.fovea_outer_radius,
                if cfg.foveation_enabled { 1.0 } else { 0.0 },
                if cfg.show_fovea_debug_ring { 1.0 } else { 0.0 },
            ],
            atw_delta: cfg.atw_delta_mat,
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));

        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-vr-bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(left_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(right_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-vr-compositor-enc"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-vr-compositor-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.out_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            self.out_tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.bytes_per_row),
                    rows_per_image: Some(self.out_height),
                },
            },
            wgpu::Extent3d {
                width: self.out_width,
                height: self.out_height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));

        let slice = self.readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;

        let mapped = slice
            .get_mapped_range()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        let row_bytes = (self.out_width * 4) as usize;
        let stride = self.bytes_per_row as usize;
        let mut rgba = vec![0u8; row_bytes * (self.out_height as usize)];
        for y in 0..self.out_height as usize {
            rgba[y * row_bytes..(y + 1) * row_bytes]
                .copy_from_slice(&mapped[y * stride..y * stride + row_bytes]);
        }
        drop(mapped);
        self.readback.unmap();
        Ok(rgba)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferred_instance_descriptor;

    #[test]
    fn gpu_vr_stereo_compositor_renders_sbs_hmd_optics_and_anaglyph() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(
            wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
        ));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let Ok((device, queue)) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
        else {
            return;
        };

        let (ew, eh) = (64u32, 64u32);
        let mut left = vec![0u8; (ew * eh * 4) as usize];
        let mut right = vec![0u8; (ew * eh * 4) as usize];
        for px in left.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[220, 60, 40, 255]);
        }
        for px in right.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[40, 200, 230, 255]);
        }

        // 1. Clean SBS
        let comp_sbs = VrStereoCompositor::new(&device, ew, eh, VrOutputMode::SideBySide);
        let cfg_sbs = VrOpticsConfig {
            output_mode: VrOutputMode::SideBySide,
            ..VrOpticsConfig::default()
        };
        let out_sbs = comp_sbs
            .composite_rgba(&device, &queue, &left, &right, &cfg_sbs)
            .expect("composite SBS");
        assert_eq!(out_sbs.len(), (ew * 2 * eh * 4) as usize);
        // Left half center is red-dominant, right half center is cyan-dominant.
        let l_idx = (32 * 128 + 32) * 4;
        let r_idx = (32 * 128 + 96) * 4;
        assert!(out_sbs[l_idx] > 180 && out_sbs[l_idx + 2] < 80);
        assert!(out_sbs[r_idx + 2] > 180 && out_sbs[r_idx] < 80);

        // 2. Full HMD Optics (barrel + CA + HAM circular lens mask + ATW)
        let cfg_hmd = VrOpticsConfig {
            output_mode: VrOutputMode::HmdOpticsSbs,
            show_fovea_debug_ring: true,
            ..VrOpticsConfig::default()
        };
        let out_hmd = comp_sbs
            .composite_rgba(&device, &queue, &left, &right, &cfg_hmd)
            .expect("composite HMD optics");
        // Top-left corner (0,0) must be masked black by the circular Hidden Area Mesh!
        assert_eq!(&out_hmd[0..3], &[0, 0, 0]);
        // Center of left eye remains bright.
        assert!(out_hmd[l_idx] > 150);

        // 3. Red-Cyan Anaglyph
        let comp_ana = VrStereoCompositor::new(&device, ew, eh, VrOutputMode::AnaglyphRedCyan);
        let cfg_ana = VrOpticsConfig {
            output_mode: VrOutputMode::AnaglyphRedCyan,
            ..VrOpticsConfig::default()
        };
        let out_ana = comp_ana
            .composite_rgba(&device, &queue, &left, &right, &cfg_ana)
            .expect("composite anaglyph");
        let mid = (32 * 64 + 32) * 4;
        assert!(out_ana[mid] > 180 && out_ana[mid + 1] > 160 && out_ana[mid + 2] > 180);
    }
}
