use crate::RenderError;
use std::{collections::HashMap, sync::OnceLock};
use wgpu::util::DeviceExt;

/// Borrowed RGBA8 texels. The material slot determines the transfer function.
#[derive(Clone, Copy)]
pub struct RgbaMap<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

impl RgbaMap<'_> {
    fn validate(self, max: u32) -> Result<(), RenderError> {
        if self.width == 0 || self.height == 0 || self.width > max || self.height > max {
            return Err(RenderError::Geometry("invalid material texture size"));
        }
        let pixels = u64::from(self.width) * u64::from(self.height);
        if pixels.checked_mul(4) != Some(self.rgba.len() as u64) {
            return Err(RenderError::Geometry("invalid material RGBA byte count"));
        }
        Ok(())
    }
}

/// Opaque glTF maps sharing one UV stream in vertex order.
#[derive(Clone, Copy)]
pub struct PbrTextureSet<'a> {
    pub texcoords: &'a [[f32; 2]],
    pub base_color: Option<RgbaMap<'a>>,
    pub metallic_roughness: Option<RgbaMap<'a>>,
    pub emissive: Option<RgbaMap<'a>>,
}

impl PbrTextureSet<'_> {
    pub(crate) fn validate(&self, vertices: usize, max: u32) -> Result<(), RenderError> {
        if self.texcoords.len() != vertices
            || !self.texcoords.iter().flatten().all(|v| v.is_finite())
        {
            return Err(RenderError::Geometry(
                "material requires one finite UV per vertex",
            ));
        }
        for map in [self.base_color, self.metallic_roughness, self.emissive]
            .into_iter()
            .flatten()
        {
            map.validate(max)?;
        }
        Ok(())
    }
}

/// A linear tangent-space map using the material's UVs and one authored tangent per vertex.
#[derive(Clone, Copy)]
pub struct TangentNormalMap<'a> {
    pub map: RgbaMap<'a>,
    pub tangents: &'a [[f32; 4]],
    pub scale: f32,
}

/// Indexed PBR material with optional glTF tangent-space normals, alpha mask cutoff, double-sided, and alpha-blend flags.
#[derive(Clone, Copy)]
pub struct IndexedMaterial<'a> {
    pub textures: PbrTextureSet<'a>,
    pub normal_map: Option<TangentNormalMap<'a>>,
    /// Alpha mask cutoff in `(0.0, 1.0]` (`0.0` disables alpha cutout / opaque).
    pub alpha_cutoff: f32,
    /// Disable back-face culling and flip geometric normals on back faces.
    pub double_sided: bool,
    /// Enable alpha-blended translucent / glass shading pass (depth-write off, Fresnel transmission).
    pub alpha_blend: bool,
}

impl<'a> From<PbrTextureSet<'a>> for IndexedMaterial<'a> {
    fn from(textures: PbrTextureSet<'a>) -> Self {
        Self {
            textures,
            normal_map: None,
            alpha_cutoff: 0.0,
            double_sided: false,
            alpha_blend: false,
        }
    }
}

impl IndexedMaterial<'_> {
    pub(crate) fn validate(self, vertices: usize, max: u32) -> Result<(), RenderError> {
        self.textures.validate(vertices, max)?;
        if !self.alpha_cutoff.is_finite() || !(0.0..=1.0).contains(&self.alpha_cutoff) {
            return Err(RenderError::Geometry(
                "alpha_cutoff must be finite and in [0.0, 1.0]",
            ));
        }
        if let Some(normal) = self.normal_map {
            normal.map.validate(max)?;
            if !normal.scale.is_finite()
                || normal.tangents.len() != vertices
                || normal.tangents.iter().any(|t| {
                    t[3].abs() != 1.0
                        || t[..3].iter().any(|v| !v.is_finite())
                        || t[..3].iter().map(|v| v * v).sum::<f32>() <= 1.0e-12
                })
            {
                return Err(RenderError::Geometry(
                    "normal mapping requires finite scale and valid signed tangents",
                ));
            }
        }
        Ok(())
    }
}

/// One opaque base-color texture. RGB is sRGB, alpha is ignored, and UVs follow vertex order.
#[derive(Clone, Copy)]
pub struct OpaqueBaseColor<'a> {
    pub texcoords: &'a [[f32; 2]],
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

impl<'a> From<OpaqueBaseColor<'a>> for PbrTextureSet<'a> {
    fn from(map: OpaqueBaseColor<'a>) -> Self {
        Self {
            texcoords: map.texcoords,
            base_color: Some(RgbaMap {
                width: map.width,
                height: map.height,
                rgba: map.rgba,
            }),
            metallic_roughness: None,
            emissive: None,
        }
    }
}

// Within one replacement, shared borrowed image bytes and format share one upload.
pub(crate) type UploadedMaps = HashMap<(usize, u32, u32, wgpu::TextureFormat), wgpu::TextureView>;

pub(crate) struct MaterialGpu {
    pub layout: wgpu::BindGroupLayout,
    pub white: wgpu::BindGroup,
    white_view: wgpu::TextureView,
    neutral_normal: wgpu::TextureView,
    default_normal_scale: wgpu::Buffer,
    sampler: wgpu::Sampler,
    srgb_mips: OnceLock<wgpu::RenderPipeline>,
    linear_mips: OnceLock<wgpu::RenderPipeline>,
}

impl MaterialGpu {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let texture_binding = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-material-layout"),
            entries: &[
                texture_binding(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                texture_binding(2),
                texture_binding(3),
                texture_binding(4),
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
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 16,
            ..Default::default()
        });
        let srgb_mips = OnceLock::new();
        let white_view = upload_texture(
            device,
            queue,
            &srgb_mips,
            RgbaMap {
                width: 1,
                height: 1,
                rgba: &[255; 4],
            },
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let linear_mips = OnceLock::new();
        let neutral_normal = upload_texture(
            device,
            queue,
            &linear_mips,
            RgbaMap {
                width: 1,
                height: 1,
                rgba: &[128, 128, 255, 255],
            },
            wgpu::TextureFormat::Rgba8Unorm,
        );
        let default_normal_scale = material_settings_buffer(device, 1.0, 0.0, false, false);
        let white = bind_material(
            device,
            &layout,
            &sampler,
            [&white_view, &white_view, &white_view, &neutral_normal],
            &default_normal_scale,
        );
        Self {
            layout,
            white,
            white_view,
            neutral_normal,
            default_normal_scale,
            sampler,
            srgb_mips,
            linear_mips,
        }
    }

    pub fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uploaded: &mut UploadedMaps,
        material: IndexedMaterial<'_>,
    ) -> wgpu::BindGroup {
        let maps = material.textures;
        let mut view =
            |map: Option<RgbaMap<'_>>, format, pipeline, fallback: &wgpu::TextureView| match map {
                Some(map) => uploaded
                    .entry((map.rgba.as_ptr() as usize, map.width, map.height, format))
                    .or_insert_with(|| upload_texture(device, queue, pipeline, map, format))
                    .clone(),
                None => fallback.clone(),
            };
        let srgb = wgpu::TextureFormat::Rgba8UnormSrgb;
        let base = view(maps.base_color, srgb, &self.srgb_mips, &self.white_view);
        let mr = view(
            maps.metallic_roughness,
            wgpu::TextureFormat::Rgba8Unorm,
            &self.linear_mips,
            &self.white_view,
        );
        let emissive = view(maps.emissive, srgb, &self.srgb_mips, &self.white_view);
        let normal = view(
            material.normal_map.map(|normal| normal.map),
            wgpu::TextureFormat::Rgba8Unorm,
            &self.linear_mips,
            &self.neutral_normal,
        );
        let normal_scale = material.normal_map.map_or(1.0, |normal| normal.scale);
        let custom_settings = material.normal_map.is_some()
            || material.alpha_cutoff > 0.0
            || material.double_sided
            || material.alpha_blend;
        let settings_buf = custom_settings.then(|| {
            material_settings_buffer(
                device,
                normal_scale,
                material.alpha_cutoff,
                material.double_sided,
                material.alpha_blend,
            )
        });
        bind_material(
            device,
            &self.layout,
            &self.sampler,
            [&base, &mr, &emissive, &normal],
            settings_buf.as_ref().unwrap_or(&self.default_normal_scale),
        )
    }
}

fn bind_material(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    [base, mr, emissive, normal]: [&wgpu::TextureView; 4],
    scale: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let texture = |binding, view| wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    };
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-material-bindings"),
        layout,
        entries: &[
            texture(0, base),
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            texture(2, mr),
            texture(3, emissive),
            texture(4, normal),
            wgpu::BindGroupEntry {
                binding: 5,
                resource: scale.as_entire_binding(),
            },
        ],
    })
}

fn material_settings_buffer(
    device: &wgpu::Device,
    normal_scale: f32,
    alpha_cutoff: f32,
    double_sided: bool,
    alpha_blend: bool,
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("aether-material-settings"),
        contents: bytemuck::bytes_of(&[
            normal_scale,
            alpha_cutoff,
            if double_sided { 1.0 } else { 0.0 },
            if alpha_blend { 1.0 } else { 0.0 },
        ]),
        usage: wgpu::BufferUsages::UNIFORM,
    })
}

fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mip_pipeline: &OnceLock<wgpu::RenderPipeline>,
    map: RgbaMap<'_>,
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: map.width,
        height: map.height,
        depth_or_array_layers: 1,
    };
    let levels = size.max_mips(wgpu::TextureDimension::D2);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-material-map"),
        size,
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        map.rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(map.width * 4),
            rows_per_image: None,
        },
        size,
    );
    if levels > 1 {
        generate_mips(
            device,
            queue,
            &texture,
            mip_pipeline.get_or_init(|| create_mip_pipeline(device, format)),
        );
    }
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn create_mip_pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::include_wgsl!("base_color_mips.wgsl"));
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("aether-material-mips"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(format.into())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn generate_mips(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    pipeline: &wgpu::RenderPipeline,
) {
    let mut encoder = device.create_command_encoder(&Default::default());
    let level_view = |level| {
        texture.create_view(&wgpu::TextureViewDescriptor {
            base_mip_level: level,
            mip_level_count: Some(1),
            ..Default::default()
        })
    };
    let layout = pipeline.get_bind_group_layout(0);
    let mut source = level_view(0);
    for level in 1..texture.mip_level_count() {
        let target = level_view(level);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&source),
            }],
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-downsample-base-color"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        source = target;
    }
    queue.submit([encoder.finish()]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a hardware GPU"]
    fn odd_srgb_mip_preserves_linear_edge_energy() {
        let renderer = pollster::block_on(crate::Renderer::try_wgpu(16, 16, false)).unwrap();
        let gpu = renderer.gpu.as_ref().unwrap();
        let size = wgpu::Extent3d {
            width: 5,
            height: 3,
            depth_or_array_layers: 1,
        };
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: size.max_mips(wgpu::TextureDimension::D2),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let mut pixels = Vec::new();
        for y in 0..3 {
            for x in 0..5 {
                pixels.extend([
                    if x == 4 { 255 } else { 0 },
                    if y == 2 { 255 } else { 0 },
                    128,
                    0,
                ]);
            }
        }
        gpu.queue.write_texture(
            texture.as_image_copy(),
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(20),
                rows_per_image: None,
            },
            size,
        );
        generate_mips(
            &gpu.device,
            &gpu.queue,
            &texture,
            &create_mip_pipeline(&gpu.device, texture.format()),
        );
        let result = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                mip_level: 2,
                ..texture.as_image_copy()
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &result,
                layout: Default::default(),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let submission = gpu.queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        result.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = send.send(r);
        });
        gpu.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .unwrap();
        receive
            .recv_timeout(std::time::Duration::from_secs(1))
            .unwrap()
            .unwrap();
        let mapped = result.slice(..).get_mapped_range().unwrap();
        for (observed, expected) in mapped.iter().zip([124, 156, 128, 255]) {
            assert!(
                observed.abs_diff(expected) <= 2,
                "unexpected minified channel {observed}, expected {expected}"
            );
        }
    }

    #[test]
    fn texture_requires_exact_uv_and_pixel_counts() {
        let map = OpaqueBaseColor {
            texcoords: &[[0.0, 1.0]; 3],
            width: 2,
            height: 1,
            rgba: &[0; 8],
        };
        let good = PbrTextureSet::from(map);
        assert!(good.validate(3, 2048).is_ok());
        assert!(PbrTextureSet {
            texcoords: &[],
            ..good
        }
        .validate(3, 2048)
        .is_err());
        assert!(PbrTextureSet {
            texcoords: &[[f32::NAN, 0.0]; 3],
            ..good
        }
        .validate(3, 2048)
        .is_err());
        assert!(good.validate(3, 1).is_err());
        let invalid = Some(RgbaMap {
            width: 2,
            height: 1,
            rgba: &[],
        });
        assert!(PbrTextureSet {
            base_color: invalid,
            ..good
        }
        .validate(3, 2048)
        .is_err());
        assert!(PbrTextureSet {
            metallic_roughness: invalid,
            ..good
        }
        .validate(3, 2048)
        .is_err());
        assert!(PbrTextureSet {
            emissive: invalid,
            ..good
        }
        .validate(3, 2048)
        .is_err());
    }

    #[test]
    fn normal_material_requires_signed_tangents_in_vertex_order() {
        let map = RgbaMap {
            width: 1,
            height: 1,
            rgba: &[128, 128, 255, 255],
        };
        let material = IndexedMaterial {
            textures: PbrTextureSet {
                texcoords: &[[0.0; 2]; 3],
                base_color: None,
                metallic_roughness: None,
                emissive: None,
            },
            normal_map: Some(TangentNormalMap {
                map,
                tangents: &[[1.0, 0.0, 0.0, -1.0]; 3],
                scale: 1.0,
            }),
            alpha_cutoff: 0.0,
            double_sided: false,
            alpha_blend: false,
        };
        assert!(material.validate(3, 2048).is_ok());
        let normal = material.normal_map.unwrap();
        for invalid in [
            TangentNormalMap {
                tangents: &[],
                ..normal
            },
            TangentNormalMap {
                tangents: &[[1.0, 0.0, 0.0, 0.0]; 3],
                ..normal
            },
            TangentNormalMap {
                tangents: &[[0.0, 0.0, 0.0, 1.0]; 3],
                ..normal
            },
            TangentNormalMap {
                scale: f32::NAN,
                ..normal
            },
        ] {
            assert!(IndexedMaterial {
                normal_map: Some(invalid),
                ..material
            }
            .validate(3, 2048)
            .is_err());
        }
    }
}
