use crate::RenderError;
use half::f16;
use std::sync::OnceLock;
use wgpu::util::DeviceExt;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DIFFUSE_SIZE: u32 = 32;
const REFLECTION_SIZE: u32 = 128;
const REFLECTION_LEVELS: u32 = REFLECTION_SIZE.ilog2() + 1;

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
    pipeline: OnceLock<wgpu::ComputePipeline>,
    loaded: bool,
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
        let group = bind(
            device,
            &layout,
            &sampler,
            &fallback,
            &fallback,
            &brdf_lut,
            &brdf_sampler,
        );
        Self {
            layout,
            group,
            sampler,
            brdf_sampler,
            brdf_lut,
            fallback,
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
            self.group = bind(
                device,
                &self.layout,
                &self.sampler,
                &self.fallback,
                &self.fallback,
                &self.brdf_lut,
                &self.brdf_sampler,
            );
            self.loaded = false;
            return Ok(());
        };
        let pixels = map.rgba16(device.limits().max_texture_dimension_2d)?;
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
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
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
                        samples: if level == 0 { 0 } else { 512 },
                        roughness: level as f32 / (REFLECTION_LEVELS - 1) as f32,
                    },
                );
            }
        }
        queue.submit([encoder.finish()]);
        self.group = bind(
            device,
            &self.layout,
            &self.sampler,
            &cube_view(&diffuse),
            &cube_view(&reflections),
            &self.brdf_lut,
            &self.brdf_sampler,
        );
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
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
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

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    diffuse: &wgpu::TextureView,
    reflection: &wgpu::TextureView,
    brdf_lut: &wgpu::TextureView,
    brdf_sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-hdr-environment"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(diffuse),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(reflection),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(brdf_lut),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(brdf_sampler),
            },
        ],
    })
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
