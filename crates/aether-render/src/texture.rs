use crate::RenderError;
use std::sync::OnceLock;

/// One opaque base-color texture. RGB is sRGB, alpha is ignored, and UVs follow vertex order.
#[derive(Clone, Copy)]
pub struct OpaqueBaseColor<'a> {
    pub texcoords: &'a [[f32; 2]],
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

impl OpaqueBaseColor<'_> {
    pub(crate) fn validate(&self, vertices: usize, max_dimension: u32) -> Result<(), RenderError> {
        if self.texcoords.len() != vertices
            || !self.texcoords.iter().flatten().all(|v| v.is_finite())
        {
            return Err(RenderError::Geometry(
                "base-color map requires one finite UV per vertex",
            ));
        }
        if self.width == 0
            || self.height == 0
            || self.width > max_dimension
            || self.height > max_dimension
        {
            return Err(RenderError::Geometry("invalid base-color texture size"));
        }
        let bytes = u64::from(self.width) * u64::from(self.height);
        if bytes.checked_mul(4) != Some(self.rgba.len() as u64) {
            return Err(RenderError::Geometry("invalid base-color RGBA byte count"));
        }
        Ok(())
    }
}

pub(crate) struct BaseColorGpu {
    pub layout: wgpu::BindGroupLayout,
    pub white: wgpu::BindGroup,
    sampler: wgpu::Sampler,
    mip_pipeline: OnceLock<wgpu::RenderPipeline>,
}

impl BaseColorGpu {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-base-color-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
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
            ..Default::default()
        });
        let mip_pipeline = OnceLock::new();
        let white = bind_texture(
            device,
            queue,
            &layout,
            &sampler,
            &mip_pipeline,
            OpaqueBaseColor {
                texcoords: &[],
                width: 1,
                height: 1,
                rgba: &[255; 4],
            },
        );
        Self {
            layout,
            white,
            sampler,
            mip_pipeline,
        }
    }

    pub fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        map: OpaqueBaseColor<'_>,
    ) -> wgpu::BindGroup {
        bind_texture(
            device,
            queue,
            &self.layout,
            &self.sampler,
            &self.mip_pipeline,
            map,
        )
    }
}

fn bind_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    mip_pipeline: &OnceLock<wgpu::RenderPipeline>,
    map: OpaqueBaseColor<'_>,
) -> wgpu::BindGroup {
    let size = wgpu::Extent3d {
        width: map.width,
        height: map.height,
        depth_or_array_layers: 1,
    };
    let levels = size.max_mips(wgpu::TextureDimension::D2);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-base-color-map"),
        size,
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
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
            mip_pipeline.get_or_init(|| create_mip_pipeline(device)),
        );
    }
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-base-color-bindings"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

fn create_mip_pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::include_wgsl!("base_color_mips.wgsl"));
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("aether-base-color-mips"),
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
            targets: &[Some(wgpu::TextureFormat::Rgba8UnormSrgb.into())],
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
            &create_mip_pipeline(&gpu.device),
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
        assert!(map.validate(3, 2048).is_ok());
        assert!(OpaqueBaseColor {
            texcoords: &[],
            ..map
        }
        .validate(3, 2048)
        .is_err());
        assert!(OpaqueBaseColor {
            texcoords: &[[f32::NAN, 0.0]; 3],
            ..map
        }
        .validate(3, 2048)
        .is_err());
        assert!(OpaqueBaseColor { rgba: &[], ..map }
            .validate(3, 2048)
            .is_err());
        assert!(map.validate(3, 1).is_err());
    }
}
