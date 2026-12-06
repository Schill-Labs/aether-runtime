//! Block-compressed textures that go to the GPU as they are cooked (BC1/BC5/BC7, ASTC), with the
//! CPU decode kept as the fallback when the device lacks the matching feature or the footprint
//! cannot be used directly.

use std::borrow::Cow;

use crate::tex_codec::{decode_level, parse_mip_blob, TexFormat};

/// One mip level of block data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompressedMip {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// A cooked texture kept compressed: every mip, largest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompressedTexture {
    pub format: TexFormat,
    pub mips: Vec<CompressedMip>,
}

impl CompressedTexture {
    /// Build from a cooked mip blob. `None` unless every level has exactly the bytes its format needs.
    pub fn from_blob(format: TexFormat, blob: &[u8]) -> Option<Self> {
        let mut mips: Vec<CompressedMip> = parse_mip_blob(blob)?
            .into_iter()
            .map(|(width, height, d)| CompressedMip { width, height, data: d.to_vec() })
            .collect();
        mips.sort_by_key(|m| std::cmp::Reverse(u64::from(m.width) * u64::from(m.height)));
        mips.iter().all(|m| m.data.len() == format.level_bytes(m.width, m.height)).then_some(Self { format, mips })
    }

    pub fn width(&self) -> u32 {
        self.mips[0].width
    }

    pub fn height(&self) -> u32 {
        self.mips[0].height
    }

    /// Bytes of block data over all mips (the VRAM cost when uploaded directly).
    pub fn vram_bytes(&self) -> usize {
        self.mips.iter().map(|m| m.data.len()).sum()
    }

    /// Decode level 0 to RGBA8 (normals get Z rebuilt).
    pub fn decode_rgba(&self) -> Vec<u8> {
        let m = &self.mips[0];
        decode_level(self.format, m.width, m.height, &m.data)
    }

    /// Drop the largest `n` mips (keeping at least one) so the texture fits a smaller budget.
    pub fn without_top_mips(&self, n: usize) -> Self {
        let n = n.min(self.mips.len() - 1);
        Self { format: self.format, mips: self.mips[n..].to_vec() }
    }

    fn mips_are_a_chain(&self) -> bool {
        let (w, h) = (self.width(), self.height());
        self.mips.iter().enumerate().all(|(l, m)| m.width == (w >> l).max(1) && m.height == (h >> l).max(1))
    }
}

fn astc_block(bx: u8, by: u8) -> Option<wgpu::AstcBlock> {
    use wgpu::AstcBlock as B;
    Some(match (bx, by) {
        (4, 4) => B::B4x4,
        (5, 4) => B::B5x4,
        (5, 5) => B::B5x5,
        (6, 5) => B::B6x5,
        (6, 6) => B::B6x6,
        (8, 5) => B::B8x5,
        (8, 6) => B::B8x6,
        (8, 8) => B::B8x8,
        (10, 5) => B::B10x5,
        (10, 6) => B::B10x6,
        (10, 8) => B::B10x8,
        (10, 10) => B::B10x10,
        (12, 10) => B::B12x10,
        (12, 12) => B::B12x12,
        _ => return None,
    })
}

/// The wgpu format `fmt` can be sampled as directly with `features`, or `None` when the texture
/// must be decoded on the CPU.
///
/// EAC R11 is decoded like BC4 (single channel). BC4 and ASTC normals are always decoded: hardware returns `(r, 0, 0)` and `(l, l, l, a)`, which
/// the material shaders do not expect. BC5 returns `(x, y, 0)`; the shaders rebuild Z when B is 0.
pub fn gpu_format(fmt: TexFormat, srgb: bool, features: wgpu::Features) -> Option<wgpu::TextureFormat> {
    use wgpu::TextureFormat as T;
    let bc = features.contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
    match fmt {
        TexFormat::Bc1 if bc => Some(if srgb { T::Bc1RgbaUnormSrgb } else { T::Bc1RgbaUnorm }),
        TexFormat::Bc5 if bc => Some(T::Bc5RgUnorm),
        TexFormat::Bc7 if bc => Some(if srgb { T::Bc7RgbaUnormSrgb } else { T::Bc7RgbaUnorm }),
        TexFormat::Astc { bx, by } if features.contains(wgpu::Features::TEXTURE_COMPRESSION_ASTC) => {
            Some(T::Astc {
                block: astc_block(bx, by)?,
                channel: if srgb { wgpu::AstcChannel::UnormSrgb } else { wgpu::AstcChannel::Unorm },
            })
        }
        TexFormat::Etc2Rgb if features.contains(wgpu::Features::TEXTURE_COMPRESSION_ETC2) => {
            Some(if srgb { T::Etc2Rgb8UnormSrgb } else { T::Etc2Rgb8Unorm })
        }
        TexFormat::Etc2Rgba if features.contains(wgpu::Features::TEXTURE_COMPRESSION_ETC2) => {
            Some(if srgb { T::Etc2Rgba8UnormSrgb } else { T::Etc2Rgba8Unorm })
        }
        TexFormat::EacRg if features.contains(wgpu::Features::TEXTURE_COMPRESSION_ETC2) => Some(T::EacRg11Unorm),
        _ => None,
    }
}

/// Upload every cooked mip directly. `None` (take the CPU fallback) when the device lacks the
/// feature, the base size is not a whole number of blocks, or the mips are not a clean chain.
pub fn upload_compressed_texture_view(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tex: &CompressedTexture,
    srgb: bool,
) -> Option<wgpu::TextureView> {
    let format = gpu_format(tex.format, srgb, device.features())?;
    let (bx, by) = tex.format.block_dims();
    let (w, h) = (tex.width(), tex.height());
    let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    if w % bx != 0 || h % by != 0 || !tex.mips_are_a_chain() || tex.mips.len() as u32 > size.max_mips(wgpu::TextureDimension::D2) {
        return None;
    }
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aether-compressed-map"),
        size,
        mip_level_count: tex.mips.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, m) in tex.mips.iter().enumerate() {
        let (blocks_x, blocks_y) = (m.width.div_ceil(bx), m.height.div_ceil(by));
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &m.data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(blocks_x * tex.format.block_bytes() as u32),
                rows_per_image: Some(blocks_y),
            },
            wgpu::Extent3d { width: blocks_x * bx, height: blocks_y * by, depth_or_array_layers: 1 },
        );
    }
    Some(texture.create_view(&wgpu::TextureViewDescriptor::default()))
}

/// Texture streaming budget hook: reduce `textures` (dropping the top mip of the currently
/// largest one, repeatedly) until the total block data fits `budget_bytes`, or every texture is down
/// to its last mip. Deterministic: ties go to the lowest index. Returns the bytes used afterwards.
pub fn apply_texture_budget(textures: &mut [CompressedTexture], budget_bytes: usize) -> usize {
    let mut total: usize = textures.iter().map(CompressedTexture::vram_bytes).sum();
    while total > budget_bytes {
        let Some(i) = (0..textures.len())
            .filter(|&i| textures[i].mips.len() > 1)
            .max_by_key(|&i| (textures[i].mips[0].data.len(), std::cmp::Reverse(i)))
        else {
            break;
        };
        total -= textures[i].mips[0].data.len();
        textures[i].mips.remove(0);
    }
    total
}

/// RGBA8 of a texture asset: borrowed when stored raw, decoded from the blocks otherwise.
pub fn cpu_rgba<'a>(rgba: &'a [u8], compressed: Option<&CompressedTexture>) -> Cow<'a, [u8]> {
    match compressed {
        Some(c) if rgba.is_empty() => Cow::Owned(c.decode_rgba()),
        _ => Cow::Borrowed(rgba),
    }
}

/// WGSL helper shared by the material shaders: BC5 samples as `(x, y, 0)`, and no valid
/// tangent-space normal has B near 0 (it encodes Z >= 0, so B >= 0.5), so a zero B means Z is
/// missing and is rebuilt as `sqrt(1 - x^2 - y^2)`. RGBA normals pass through unchanged.
pub const NORMAL_REBUILD_WGSL: &str = "fn aether_rebuild_encoded_normal(s: vec3<f32>) -> vec3<f32> {
    if s.z < 0.02 {
        let xy = s.xy * 2.0 - vec2<f32>(1.0);
        let z = sqrt(max(1.0 - dot(xy, xy), 0.0));
        return vec3<f32>(s.xy, z * 0.5 + 0.5);
    }
    return s;
}
";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tex_codec::{encode_level, reconstruct_normal_z, TexQuality};

    #[test]
    fn the_budget_drops_top_mips_of_the_biggest_textures_first() {
        let mut texs = vec![test_chain(TexFormat::Bc7, 64), test_chain(TexFormat::Bc7, 16)];
        let full: usize = texs.iter().map(CompressedTexture::vram_bytes).sum();
        let used = apply_texture_budget(&mut texs, full / 2);
        assert!(used <= full / 2);
        assert_eq!(texs[1].width(), 16, "the small texture is untouched while the big one can still shrink");
        assert!(texs[0].width() < 64);
        assert_eq!(apply_texture_budget(&mut texs, 0), texs.iter().map(CompressedTexture::vram_bytes).sum::<usize>());
        assert!(texs.iter().all(|t| t.mips.len() == 1));
    }

    #[test]
    fn gpu_format_requires_the_matching_feature() {
        let none = wgpu::Features::empty();
        let bc = wgpu::Features::TEXTURE_COMPRESSION_BC;
        let astc = wgpu::Features::TEXTURE_COMPRESSION_ASTC;
        for fmt in [TexFormat::Bc1, TexFormat::Bc5, TexFormat::Bc7, TexFormat::Astc { bx: 6, by: 6 }] {
            assert_eq!(gpu_format(fmt, true, none), None, "{fmt:?} must fall back without features");
        }
        assert_eq!(gpu_format(TexFormat::Bc7, true, bc), Some(wgpu::TextureFormat::Bc7RgbaUnormSrgb));
        assert_eq!(gpu_format(TexFormat::Bc7, false, bc), Some(wgpu::TextureFormat::Bc7RgbaUnorm));
        assert_eq!(gpu_format(TexFormat::Bc5, false, bc), Some(wgpu::TextureFormat::Bc5RgUnorm));
        assert_eq!(gpu_format(TexFormat::Bc7, true, astc), None, "BC needs the BC feature");
        assert!(gpu_format(TexFormat::Astc { bx: 8, by: 8 }, true, astc).is_some());
        assert_eq!(gpu_format(TexFormat::Astc { bx: 8, by: 8 }, true, bc), None);
        assert_eq!(gpu_format(TexFormat::Bc4, false, bc), None);
        assert_eq!(gpu_format(TexFormat::AstcNormal { bx: 4, by: 4 }, false, astc), None);
    }

    fn test_chain(fmt: TexFormat, size: u32) -> CompressedTexture {
        let mut mips = Vec::new();
        let mut s = size;
        let mut l = 0;
        while s >= 1 {
            let mut rgba = Vec::new();
            for y in 0..s {
                for x in 0..s {
                    let (u, v) = (x as f32 / s as f32 - 0.5, y as f32 / s as f32 - 0.5);
                    if fmt == TexFormat::Bc5 {
                        let (nx, ny) = (u * 1.2, v * 1.2);
                        rgba.extend_from_slice(&[((nx * 0.5 + 0.5) * 255.0) as u8, ((ny * 0.5 + 0.5) * 255.0) as u8, 0, 255]);
                    } else {
                        let edge = if (u + v * 0.5).abs() < 0.1 { 255 } else { 20 };
                        rgba.extend_from_slice(&[(u * 400.0 + 128.0) as u8, (v * 300.0 + 100.0) as u8, edge, 255 - (l * 20) as u8]);
                    }
                }
            }
            let data = encode_level(fmt, TexQuality::Normal, s, s, &rgba);
            mips.push(CompressedMip { width: s, height: s, data });
            s /= 2;
            l += 1;
        }
        CompressedTexture { format: fmt, mips }
    }

    fn device(features: wgpu::Features) -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(wgpu::Backends::PRIMARY));
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .ok()?;
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("compressed-tex-test"),
            required_features: adapter.features() & features,
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        }))
        .ok()
    }

    /// Read one mip level back through the shader (`textureLoad`, so no filtering) as RGBA8.
    fn read_level(device: &wgpu::Device, queue: &wgpu::Queue, view: &wgpu::TextureView, level: u32, size: u32, rebuild: bool) -> Vec<u8> {
        let body = if rebuild {
            "let s = textureLoad(t, vec2<i32>(pos.xy), LEVEL).rgb;\n    return vec4<f32>(aether_rebuild_encoded_normal(s), 1.0);"
        } else {
            "return textureLoad(t, vec2<i32>(pos.xy), LEVEL);"
        };
        let src = format!(
            "@group(0) @binding(0) var t: texture_2d<f32>;\n{NORMAL_REBUILD_WGSL}\n@vertex fn vs(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {{\n    let x = f32((vid << 1u) & 2u) * 2.0 - 1.0;\n    let y = f32(vid & 2u) * 2.0 - 1.0;\n    return vec4<f32>(x, y, 0.0, 1.0);\n}}\n@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {{\n    {}\n}}\n",
            body.replace("LEVEL", &level.to_string())
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(src.into()) });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) }],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let out = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let out_view = out.create_view(&Default::default());
        let row = 256u32;
        let rb = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * size),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rp.set_pipeline(&pipe);
            rp.set_bind_group(0, &bg, &[]);
            rp.draw(0..3, 0..1);
        }
        enc.copy_texture_to_buffer(
            out.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &rb,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(size) },
            },
            wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        let slice = rb.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = slice.get_mapped_range().unwrap();
        let mut px = Vec::new();
        for y in 0..size as usize {
            px.extend_from_slice(&data[y * row as usize..y * row as usize + size as usize * 4]);
        }
        px
    }

    fn max_diff(a: &[u8], b: &[u8], channels: usize) -> i32 {
        a.chunks(4).zip(b.chunks(4)).flat_map(|(p, q)| (0..channels).map(move |c| (i32::from(p[c]) - i32::from(q[c])).abs())).max().unwrap_or(0)
    }

    #[test]
    fn gpu_upload_of_bc7_and_bc5_matches_the_cpu_decode_on_every_mip() {
        let Some((device, queue)) = device(wgpu::Features::TEXTURE_COMPRESSION_BC) else {
            eprintln!("skipped: no GPU adapter");
            return;
        };
        if !device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC) {
            eprintln!("skipped: adapter has no BC support");
            return;
        }
        eprintln!("running on a BC-capable adapter");
        for (fmt, rebuild, tol) in [(TexFormat::Bc7, false, 2), (TexFormat::Bc5, true, 3)] {
            let tex = test_chain(fmt, 32);
            let view = upload_compressed_texture_view(&device, &queue, &tex, false).expect("direct upload");
            for (l, m) in tex.mips.iter().enumerate() {
                let mut cpu = decode_level(fmt, m.width, m.height, &m.data);
                if fmt == TexFormat::Bc5 {
                    reconstruct_normal_z(&mut cpu);
                }
                let gpu = read_level(&device, &queue, &view, l as u32, m.width, rebuild);
                let channels = if fmt == TexFormat::Bc5 { 3 } else { 4 };
                let d = max_diff(&gpu, &cpu, channels);
                assert!(d <= tol, "{fmt:?} mip {l} ({}x{}): GPU vs CPU decode differ by {d}", m.width, m.height);
            }
        }
    }

    #[test]
    fn upload_takes_the_fallback_when_the_feature_is_absent_or_the_size_is_unsuitable() {
        let Some((device, queue)) = device(wgpu::Features::empty()) else { return };
        assert!(!device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC));
        let tex = test_chain(TexFormat::Bc7, 16);
        assert!(upload_compressed_texture_view(&device, &queue, &tex, true).is_none(), "no BC feature: must decode on the CPU");
        // the CPU fallback still has everything it needs
        assert_eq!(cpu_rgba(&[], Some(&tex)).len(), 16 * 16 * 4);
        // with the feature, a base size that is not a whole number of blocks also falls back
        if let Some((bcdev, bcq)) = self::device(wgpu::Features::TEXTURE_COMPRESSION_BC) {
            if bcdev.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC) {
                let odd = CompressedTexture {
                    format: TexFormat::Bc7,
                    mips: vec![CompressedMip { width: 6, height: 6, data: encode_level(TexFormat::Bc7, TexQuality::Fast, 6, 6, &[200u8; 6 * 6 * 4]) }],
                };
                assert!(upload_compressed_texture_view(&bcdev, &bcq, &odd, true).is_none());
            }
        }
    }
}
