use crate::RenderError;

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
            ..Default::default()
        });
        let white = bind_texture(
            device,
            queue,
            &layout,
            &sampler,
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
        }
    }

    pub fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        map: OpaqueBaseColor<'_>,
    ) -> wgpu::BindGroup {
        bind_texture(device, queue, &self.layout, &self.sampler, map)
    }
}

fn bind_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    map: OpaqueBaseColor<'_>,
) -> wgpu::BindGroup {
    let size = wgpu::Extent3d {
        width: map.width,
        height: map.height,
        depth_or_array_layers: 1,
    };
    // shortcut: one mip level for the initial opaque path. Add mip generation with authored sampler support.
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-base-color-map"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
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

#[cfg(test)]
mod tests {
    use super::*;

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
