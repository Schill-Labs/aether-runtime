use crate::pso::PsoDeviceExt;
use crate::RenderError;
use half::f16;
use std::sync::OnceLock;
use wgpu::util::DeviceExt;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DIFFUSE_SIZE: u32 = 32;
const REFLECTION_SIZE: u32 = 256;
const REFLECTION_LEVELS: u32 = REFLECTION_SIZE.ilog2() + 1;
const MAX_ENV_LIGHTS: usize = 8;

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct EnvLightGpu {
    /// Panorama-space unit direction (xyz) + sin(half_angle) for area-disk sampling (w).
    dir_sin_half: [f32; 4],
    /// Integrated excess flux (rgb = integral of L_excess dOmega) + pad (w).
    flux_pad: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct EnvLightsUniform {
    count_pad: [u32; 4],
    lights: [EnvLightGpu; MAX_ENV_LIGHTS],
}

/// Linear HDR panorama, ordered west-to-east per row and north-to-south across rows.
/// Its +X direction is centered horizontally and +Z lies one quarter-turn to its right.
#[derive(Clone, Copy)]
pub struct HdrEnvironment<'a> {
    pub width: u32,
    pub height: u32,
    pub rgb: &'a [[f32; 3]],
}

impl HdrEnvironment<'_> {
    fn rgba16(self, limit: u32) -> Result<Vec<[u16; 4]>, RenderError> {
        if self.width < 2
            || self.height == 0
            || self.width > limit
            || self.height > limit
            || u64::from(self.width) * u64::from(self.height) != self.rgb.len() as u64
        {
            return Err(RenderError::Lighting("invalid HDR panorama dimensions"));
        }
        self.rgb
            .iter()
            .map(|&[r, g, b]| {
                if [r, g, b]
                    .iter()
                    .any(|value| !(0.0..=f16::MAX.to_f32()).contains(value))
                {
                    return Err(RenderError::Lighting(
                        "HDR panorama radiance exceeds the finite RGBA16F range",
                    ));
                }
                Ok([r, g, b, 1.0].map(|value| f16::from_f32(value).to_bits()))
            })
            .collect()
    }
}

pub(crate) struct EnvironmentGpu {
    pub layout: wgpu::BindGroupLayout,
    pub group: wgpu::BindGroup,
    sampler: wgpu::Sampler,
    brdf_sampler: wgpu::Sampler,
    brdf_lut: wgpu::TextureView,
    fallback: wgpu::TextureView,
    lights_buf: wgpu::Buffer,
    pipeline: OnceLock<wgpu::ComputePipeline>,
    pub loaded: bool,
    rotation: [f32; 2],
}

impl EnvironmentGpu {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::Cube,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-hdr-environment-layout"),
            entries: &[
                entry(0),
                entry(1),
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
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let brdf_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-brdf-lut-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let brdf_lut = compute_brdf_lut(device, queue);
        let fallback = cube_view(&make_cube(device, 1, 1, false));
        let empty_lights = EnvLightsUniform::default();
        let lights_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-hdr-env-lights"),
            contents: bytemuck::bytes_of(&empty_lights),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let group = bind(EnvBindArgs {
            device,
            layout: &layout,
            sampler: &sampler,
            diffuse: &fallback,
            reflection: &fallback,
            brdf_lut: &brdf_lut,
            brdf_sampler: &brdf_sampler,
            lights_buf: &lights_buf,
        });
        Self {
            layout,
            group,
            sampler,
            brdf_sampler,
            brdf_lut,
            fallback,
            lights_buf,
            pipeline: OnceLock::new(),
            loaded: false,
            rotation: [1.0, 0.0],
        }
    }

    pub fn set_map(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        map: Option<HdrEnvironment<'_>>,
    ) -> Result<(), RenderError> {
        let Some(map) = map else {
            let empty_lights = EnvLightsUniform::default();
            queue.write_buffer(&self.lights_buf, 0, bytemuck::bytes_of(&empty_lights));
            self.group = bind(EnvBindArgs {
                device,
                layout: &self.layout,
                sampler: &self.sampler,
                diffuse: &self.fallback,
                reflection: &self.fallback,
                brdf_lut: &self.brdf_lut,
                brdf_sampler: &self.brdf_sampler,
                lights_buf: &self.lights_buf,
            });
            self.loaded = false;
            return Ok(());
        };
        let max_dim = device.limits().max_texture_dimension_2d;
        // Validate input panorama bounds and finiteness before light splitting.
        let _ = map.rgba16(max_dim)?;
        let (residual_rgb, extracted_lights) = extract_hdri_lights(map);
        let residual_map = HdrEnvironment {
            width: map.width,
            height: map.height,
            rgb: &residual_rgb,
        };
        let pixels = residual_map.rgba16(max_dim)?;
        queue.write_buffer(&self.lights_buf, 0, bytemuck::bytes_of(&extracted_lights));
        let size = wgpu::Extent3d {
            width: map.width,
            height: map.height,
            depth_or_array_layers: 1,
        };
        let panorama = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-hdr-panorama"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            panorama.as_image_copy(),
            bytemuck::cast_slice(&pixels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(map.width * 8),
                rows_per_image: None,
            },
            size,
        );
        let panorama = panorama.create_view(&Default::default());
        let source_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let pipe = self.pipeline.get_or_init(|| {
            let shader = device.create_shader_module(wgpu::include_wgsl!("environment.wgsl"));
            device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
                label: Some("aether-hdr-environment-convolution"),
                layout: None,
                module: &shader,
                entry_point: Some("prefilter"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let diffuse = make_cube(device, DIFFUSE_SIZE, 1, true);
        let reflections = make_cube(device, REFLECTION_SIZE, REFLECTION_LEVELS, true);
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let context = Prefilter {
                device,
                pipeline: pipe,
                panorama: &panorama,
                sampler: &source_sampler,
            };
            context.dispatch(
                &mut encoder,
                &diffuse,
                0,
                Params {
                    size: DIFFUSE_SIZE,
                    mode: 0,
                    samples: 2048,
                    roughness: 0.0,
                },
            );
            for level in 0..REFLECTION_LEVELS {
                context.dispatch(
                    &mut encoder,
                    &reflections,
                    level,
                    Params {
                        size: REFLECTION_SIZE >> level,
                        mode: 1,
                        samples: if level == 0 { 0 } else { 1024 },
                        roughness: level as f32 / (REFLECTION_LEVELS - 1) as f32,
                    },
                );
            }
        }
        queue.submit([encoder.finish()]);
        self.group = bind(EnvBindArgs {
            device,
            layout: &self.layout,
            sampler: &self.sampler,
            diffuse: &cube_view(&diffuse),
            reflection: &cube_view(&reflections),
            brdf_lut: &self.brdf_lut,
            brdf_sampler: &self.brdf_sampler,
            lights_buf: &self.lights_buf,
        });
        self.loaded = true;
        Ok(())
    }

    pub fn set_yaw(&mut self, degrees: f32) -> Result<(), RenderError> {
        if !degrees.is_finite() {
            return Err(RenderError::Lighting("HDR environment yaw must be finite"));
        }
        let (sin, cos) = degrees.rem_euclid(360.0).to_radians().sin_cos();
        self.rotation = [cos, sin];
        Ok(())
    }

    pub fn uniforms(&self) -> [f32; 4] {
        [
            self.rotation[0],
            self.rotation[1],
            (REFLECTION_LEVELS - 1) as f32,
            u32::from(self.loaded) as f32,
        ]
    }
}

fn make_cube(device: &wgpu::Device, size: u32, levels: u32, prefiltered: bool) -> wgpu::Texture {
    let mut usage = wgpu::TextureUsages::TEXTURE_BINDING;
    if prefiltered {
        usage |= wgpu::TextureUsages::STORAGE_BINDING;
    }
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-hdr-environment-cube"),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 6,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage,
        view_formats: &[],
    })
}

fn cube_view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::Cube),
        usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
        ..Default::default()
    })
}

fn compute_brdf_lut(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    const LUT_SIZE: u32 = 64;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-ggx-brdf-lut"),
        size: wgpu::Extent3d {
            width: LUT_SIZE,
            height: LUT_SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
        view_formats: &[],
    });
    let storage_view = texture.create_view(&wgpu::TextureViewDescriptor {
        usage: Some(wgpu::TextureUsages::STORAGE_BINDING),
        ..Default::default()
    });
    let shader = device.create_shader_module(wgpu::include_wgsl!("brdf_lut.wgsl"));
    let pipeline = device.create_compute_pipeline_cached(&wgpu::ComputePipelineDescriptor {
        label: Some("aether-ggx-brdf-lut-pipeline"),
        layout: None,
        module: &shader,
        entry_point: Some("integrate_brdf"),
        compilation_options: Default::default(),
        cache: None,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-ggx-brdf-lut-bg"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&storage_view),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        let groups = LUT_SIZE.div_ceil(8);
        pass.dispatch_workgroups(groups, groups, 1);
    }
    queue.submit([encoder.finish()]);
    texture.create_view(&wgpu::TextureViewDescriptor {
        usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
        ..Default::default()
    })
}

struct EnvBindArgs<'a> {
    device: &'a wgpu::Device,
    layout: &'a wgpu::BindGroupLayout,
    sampler: &'a wgpu::Sampler,
    diffuse: &'a wgpu::TextureView,
    reflection: &'a wgpu::TextureView,
    brdf_lut: &'a wgpu::TextureView,
    brdf_sampler: &'a wgpu::Sampler,
    lights_buf: &'a wgpu::Buffer,
}

fn bind(args: EnvBindArgs<'_>) -> wgpu::BindGroup {
    args.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-hdr-environment"),
        layout: args.layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(args.diffuse),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(args.reflection),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(args.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(args.brdf_lut),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(args.brdf_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: args.lights_buf.as_entire_binding(),
            },
        ],
    })
}

/// Automatically partition a loaded HDR panorama into `L_total = L_residual + sum_k L_peak_k`
/// (up to `MAX_ENV_LIGHTS` compact area lights for exact Next-Event Estimation) so bright studio
/// softboxes or solar disks cast noise-free hardware RT soft shadows and exact GGX highlights,
/// while the smooth low-variance residual sky feeds prefiltered IBL and 2-bounce RT GI.
fn extract_hdri_lights(map: HdrEnvironment<'_>) -> (Vec<[f32; 3]>, EnvLightsUniform) {
    let mut residual = map.rgb.to_vec();
    let mut out = EnvLightsUniform::default();
    let w = map.width as usize;
    let h = map.height as usize;
    if w < 16 || h < 8 {
        return (residual, out);
    }

    let dtheta = std::f32::consts::PI / h as f32;
    let dphi = std::f32::consts::TAU / w as f32;
    let mut row_cos_el = Vec::with_capacity(h);
    let mut row_sin_el = Vec::with_capacity(h);
    let mut row_domega = Vec::with_capacity(h);
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let el = (0.5 - v) * std::f32::consts::PI;
        let ce = el.cos();
        let se = el.sin();
        row_cos_el.push(ce);
        row_sin_el.push(se);
        row_domega.push(ce * dtheta * dphi);
    }
    let mut col_cos_az = Vec::with_capacity(w);
    let mut col_sin_az = Vec::with_capacity(w);
    for x in 0..w {
        let u = (x as f32 + 0.5) / w as f32;
        let az = (u - 0.5) * std::f32::consts::TAU;
        col_cos_az.push(az.cos());
        col_sin_az.push(az.sin());
    }

    let mut total_luma_w = 0.0_f64;
    for (y, &domega) in row_domega.iter().enumerate() {
        let dw = domega as f64;
        let row = &map.rgb[y * w..(y + 1) * w];
        let mut row_sum = 0.0_f64;
        for &[r, g, b] in row {
            row_sum += (0.2126 * r + 0.7152 * g + 0.0722 * b) as f64;
        }
        total_luma_w += row_sum * dw;
    }
    let mean_luma = (total_luma_w / (4.0 * std::f64::consts::PI)) as f32;
    let thresh = (mean_luma * 3.5).max(2.5);

    let mut rem_rgb = vec![[0.0_f32; 3]; w * h];
    let mut rem_luma = vec![0.0_f32; w * h];
    let mut active_indices = Vec::new();
    for (i, &[r, g, b]) in map.rgb.iter().enumerate() {
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        if luma > thresh {
            let scale = (1.0 - thresh / luma).max(0.0);
            rem_rgb[i] = [r * scale, g * scale, b * scale];
            rem_luma[i] = luma * scale;
            active_indices.push(i);
        }
    }
    if active_indices.is_empty() {
        return (residual, out);
    }

    let cos_radius = 24.0_f32.to_radians().cos();
    let mut count = 0usize;
    for _ in 0..MAX_ENV_LIGHTS {
        let mut best_idx = usize::MAX;
        let mut best_luma = 0.5_f32;
        for &idx in &active_indices {
            let l = rem_luma[idx];
            if l > best_luma {
                best_luma = l;
                best_idx = idx;
            }
        }
        if best_idx == usize::MAX {
            break;
        }
        let sy = best_idx / w;
        let sx = best_idx % w;
        let sdir = [
            row_cos_el[sy] * col_cos_az[sx],
            row_sin_el[sy],
            row_cos_el[sy] * col_sin_az[sx],
        ];

        let mut cdir = [0.0_f64; 3];
        let mut flux = [0.0_f64; 3];
        let mut tot_w = 0.0_f64;
        let mut cluster = Vec::new();
        for &idx in &active_indices {
            let l = rem_luma[idx];
            if l <= 0.0 {
                continue;
            }
            let y = idx / w;
            let x = idx % w;
            let dx = row_cos_el[y] * col_cos_az[x];
            let dy = row_sin_el[y];
            let dz = row_cos_el[y] * col_sin_az[x];
            if dx * sdir[0] + dy * sdir[1] + dz * sdir[2] >= cos_radius {
                let dw = row_domega[y] as f64;
                let w_px = (l as f64) * dw;
                cdir[0] += (dx as f64) * w_px;
                cdir[1] += (dy as f64) * w_px;
                cdir[2] += (dz as f64) * w_px;
                let rgb = rem_rgb[idx];
                flux[0] += (rgb[0] as f64) * dw;
                flux[1] += (rgb[1] as f64) * dw;
                flux[2] += (rgb[2] as f64) * dw;
                tot_w += w_px;
                cluster.push(idx);
            }
        }
        let len = (cdir[0] * cdir[0] + cdir[1] * cdir[1] + cdir[2] * cdir[2]).sqrt();
        if tot_w < 1e-5 || len < 1e-6 {
            break;
        }
        let cdir = [(cdir[0] / len) as f32, (cdir[1] / len) as f32, (cdir[2] / len) as f32];
        let mut dot_sum = 0.0_f64;
        for &idx in &cluster {
            let y = idx / w;
            let x = idx % w;
            let dx = row_cos_el[y] * col_cos_az[x];
            let dy = row_sin_el[y];
            let dz = row_cos_el[y] * col_sin_az[x];
            let d = (dx * cdir[0] + dy * cdir[1] + dz * cdir[2]).clamp(-1.0, 1.0);
            dot_sum += (d as f64) * (rem_luma[idx] as f64) * (row_domega[y] as f64);
            // Subtract clustered excess from residual so energy is 100% conserved.
            let sub = rem_rgb[idx];
            residual[idx][0] = (residual[idx][0] - sub[0]).max(0.0);
            residual[idx][1] = (residual[idx][1] - sub[1]).max(0.0);
            residual[idx][2] = (residual[idx][2] - sub[2]).max(0.0);
            rem_rgb[idx] = [0.0; 3];
            rem_luma[idx] = 0.0;
        }
        let mean_cos = (dot_sum / tot_w) as f32;
        let sin_half = (2.0 * (1.0 - mean_cos)).clamp(1e-4, 0.25).sqrt();
        out.lights[count] = EnvLightGpu {
            dir_sin_half: [cdir[0], cdir[1], cdir[2], sin_half],
            flux_pad: [flux[0] as f32, flux[1] as f32, flux[2] as f32, 0.0],
        };
        count += 1;
    }
    out.count_pad[0] = count as u32;
    (residual, out)
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    size: u32,
    mode: u32,
    samples: u32,
    roughness: f32,
}

struct Prefilter<'a> {
    device: &'a wgpu::Device,
    pipeline: &'a wgpu::ComputePipeline,
    panorama: &'a wgpu::TextureView,
    sampler: &'a wgpu::Sampler,
}

impl Prefilter<'_> {
    fn dispatch(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::Texture,
        mip: u32,
        params: Params,
    ) {
        let target = output.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            usage: Some(wgpu::TextureUsages::STORAGE_BINDING),
            base_mip_level: mip,
            mip_level_count: Some(1),
            ..Default::default()
        });
        let uniforms = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-environment-convolution-params"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(self.panorama),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&target),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: uniforms.as_entire_binding(),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        let groups = params.size.div_ceil(8);
        pass.dispatch_workgroups(groups, groups, 6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_high_dynamic_range_and_rejects_malformed_panorama() {
        let map = HdrEnvironment {
            width: 2,
            height: 1,
            rgb: &[[12.0, 0.125, 0.0], [1.0; 3]],
        };
        let packed = map.rgba16(2).unwrap();
        assert_eq!(
            packed[0].map(|bits| f16::from_bits(bits).to_f32()),
            [12.0, 0.125, 0.0, 1.0]
        );
        assert!(map.rgba16(1).is_err());
        assert!(HdrEnvironment {
            rgb: &[[1.0; 3]],
            ..map
        }
        .rgba16(2)
        .is_err());
        assert!(HdrEnvironment {
            rgb: &[[f32::NAN; 3], [0.0; 3]],
            ..map
        }
        .rgba16(2)
        .is_err());
        assert!(HdrEnvironment {
            rgb: &[[100_000.0; 3], [0.0; 3]],
            ..map
        }
        .rgba16(2)
        .is_err());
    }
}
