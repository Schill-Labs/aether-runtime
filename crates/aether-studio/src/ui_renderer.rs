use aether_render::pso::PsoDeviceExt;
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

pub const GLYPH_W: u32 = 8;
pub const GLYPH_H: u32 = 16;
const FIRST_ASCII: u8 = 0x20;
const LAST_ASCII: u8 = 0x7E;
const GLYPH_COUNT: u32 = (LAST_ASCII - FIRST_ASCII + 1) as u32;
const ATLAS_COLS: u32 = 16;
const ATLAS_ROWS: u32 = GLYPH_COUNT.div_ceil(ATLAS_COLS);
const ATLAS_W: u32 = ATLAS_COLS * GLYPH_W;
const ATLAS_H: u32 = ATLAS_ROWS * GLYPH_H;

const HQ_CELL_W: u32 = 32;
const HQ_CELL_H: u32 = 32;
const HQ_ATLAS_COLS: u32 = 16;
const HQ_ATLAS_ROWS: u32 = 6;
const HQ_ATLAS_W: u32 = HQ_ATLAS_COLS * HQ_CELL_W; // 512
const HQ_ATLAS_H: u32 = HQ_ATLAS_ROWS * HQ_CELL_H; // 192
const HQ_SUPERSAMPLE: f32 = 2.0;

#[derive(Clone, Copy, Debug)]
struct GlyphEntry {
    uv_rect: [f32; 4],
    x_off: f32,
    y_off: f32,
    w: f32,
    h: f32,
    advance: f32,
}

struct FontAtlasData {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    glyphs: [GlyphEntry; 95],
    antialiased: bool,
}

static STUDIO_FONT_ATLAS: OnceLock<FontAtlasData> = OnceLock::new();

fn studio_font_atlas() -> &'static FontAtlasData {
    STUDIO_FONT_ATLAS.get_or_init(build_studio_font_atlas)
}

#[cfg(windows)]
fn try_build_win32_segoe_atlas() -> Option<FontAtlasData> {
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateFontW, DeleteDC, DeleteObject, GetGlyphOutlineW, GetTextMetricsW,
        SelectObject, ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH,
        FF_SWISS, FIXED, FW_NORMAL, GGO_GRAY8_BITMAP, GLYPHMETRICS, MAT2, OUT_TT_PRECIS,
        TEXTMETRICW,
    };

    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return None;
        }
        let mut face: Vec<u16> = "Segoe UI".encode_utf16().collect();
        face.push(0);
        // 28px em height at 2x supersampling => crisp 14px logical UI font (fits 16px line height).
        let hfont = CreateFontW(
            -28,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
            PCWSTR(face.as_ptr()),
        );
        if hfont.is_invalid() {
            let _ = DeleteDC(hdc);
            return None;
        }
        let old_obj = SelectObject(hdc, hfont.into());
        let mut tm = TEXTMETRICW::default();
        if !GetTextMetricsW(hdc, &mut tm).as_bool() {
            let _ = SelectObject(hdc, old_obj);
            let _ = DeleteObject(hfont.into());
            let _ = DeleteDC(hdc);
            return None;
        }
        let ascent = tm.tmAscent.max(1) as f32;

        let mat2 = MAT2 {
            eM11: FIXED { fract: 0, value: 1 },
            eM12: FIXED { fract: 0, value: 0 },
            eM21: FIXED { fract: 0, value: 0 },
            eM22: FIXED { fract: 0, value: 1 },
        };

        let mut pixels = vec![0u8; (HQ_ATLAS_W * HQ_ATLAS_H) as usize];
        let mut glyphs = [GlyphEntry {
            uv_rect: [0.0; 4],
            x_off: 0.0,
            y_off: 0.0,
            w: 0.0,
            h: 0.0,
            advance: 6.0,
        }; 95];

        let mut populated_bytes = 0usize;
        for code in FIRST_ASCII..=LAST_ASCII {
            let idx = (code - FIRST_ASCII) as usize;
            let col = (idx as u32) % HQ_ATLAS_COLS;
            let row = (idx as u32) / HQ_ATLAS_COLS;
            let cell_x = col * HQ_CELL_W;
            let cell_y = row * HQ_CELL_H;

            let mut gm = GLYPHMETRICS::default();
            let byte_count = GetGlyphOutlineW(
                hdc,
                code as u32,
                GGO_GRAY8_BITMAP,
                &mut gm,
                0,
                None,
                &mat2,
            );
            let adv_logical = (gm.gmCellIncX.max(6) as f32 / HQ_SUPERSAMPLE).clamp(3.0, 14.0);
            if byte_count == u32::MAX || byte_count == 0 || gm.gmBlackBoxX == 0 || gm.gmBlackBoxY == 0
            {
                glyphs[idx] = GlyphEntry {
                    uv_rect: [0.0; 4],
                    x_off: 0.0,
                    y_off: 0.0,
                    w: 0.0,
                    h: 0.0,
                    advance: adv_logical,
                };
                continue;
            }

            let mut buf = vec![0u8; byte_count as usize];
            let written = GetGlyphOutlineW(
                hdc,
                code as u32,
                GGO_GRAY8_BITMAP,
                &mut gm,
                byte_count,
                Some(buf.as_mut_ptr().cast()),
                &mat2,
            );
            if written == u32::MAX {
                glyphs[idx].advance = adv_logical;
                continue;
            }

            let stride = ((gm.gmBlackBoxX + 3) & !3) as usize;
            let copy_w = gm.gmBlackBoxX.min(HQ_CELL_W - 2);
            let copy_h = gm.gmBlackBoxY.min(HQ_CELL_H - 2);
            let dst_x0 = cell_x + 1;
            let dst_y0 = cell_y + 1;

            for y in 0..copy_h {
                for x in 0..copy_w {
                    let src_idx = y as usize * stride + x as usize;
                    if src_idx < buf.len() {
                        let level = buf[src_idx].min(64) as u32;
                        let alpha = ((level * 255 + 32) / 64).min(255) as u8;
                        if alpha > 0 {
                            populated_bytes += 1;
                        }
                        pixels[((dst_y0 + y) * HQ_ATLAS_W + (dst_x0 + x)) as usize] = alpha;
                    }
                }
            }

            let u0 = dst_x0 as f32 / HQ_ATLAS_W as f32;
            let v0 = dst_y0 as f32 / HQ_ATLAS_H as f32;
            let u1 = (dst_x0 + copy_w) as f32 / HQ_ATLAS_W as f32;
            let v1 = (dst_y0 + copy_h) as f32 / HQ_ATLAS_H as f32;
            let x_off = gm.gmptGlyphOrigin.x as f32 / HQ_SUPERSAMPLE;
            let y_off = (ascent - gm.gmptGlyphOrigin.y as f32) / HQ_SUPERSAMPLE;

            glyphs[idx] = GlyphEntry {
                uv_rect: [u0, v0, u1, v1],
                x_off,
                y_off,
                w: copy_w as f32 / HQ_SUPERSAMPLE,
                h: copy_h as f32 / HQ_SUPERSAMPLE,
                advance: adv_logical,
            };
        }

        let _ = SelectObject(hdc, old_obj);
        let _ = DeleteObject(hfont.into());
        let _ = DeleteDC(hdc);

        if populated_bytes < 500 {
            return None;
        }
        Some(FontAtlasData {
            width: HQ_ATLAS_W,
            height: HQ_ATLAS_H,
            pixels,
            glyphs,
            antialiased: true,
        })
    }
}

fn build_studio_font_atlas() -> FontAtlasData {
    #[cfg(windows)]
    if let Some(win_atlas) = try_build_win32_segoe_atlas() {
        return win_atlas;
    }

    let pixels = build_ascii_atlas_r8();
    let mut glyphs = [GlyphEntry {
        uv_rect: [0.0; 4],
        x_off: 0.0,
        y_off: 0.0,
        w: GLYPH_W as f32,
        h: GLYPH_H as f32,
        advance: GLYPH_W as f32,
    }; 95];
    for code in FIRST_ASCII..=LAST_ASCII {
        let idx = (code - FIRST_ASCII) as usize;
        let col = (idx as u32) % ATLAS_COLS;
        let row = (idx as u32) / ATLAS_COLS;
        glyphs[idx] = GlyphEntry {
            uv_rect: [
                (col * GLYPH_W) as f32 / ATLAS_W as f32,
                (row * GLYPH_H) as f32 / ATLAS_H as f32,
                ((col + 1) * GLYPH_W) as f32 / ATLAS_W as f32,
                ((row + 1) * GLYPH_H) as f32 / ATLAS_H as f32,
            ],
            x_off: 0.0,
            y_off: 0.0,
            w: if code == b' ' { 0.0 } else { GLYPH_W as f32 },
            h: if code == b' ' { 0.0 } else { GLYPH_H as f32 },
            advance: GLYPH_W as f32,
        };
    }
    FontAtlasData {
        width: ATLAS_W,
        height: ATLAS_H,
        pixels,
        glyphs,
        antialiased: false,
    }
}

/// Side length of one thumbnail in the image atlas.
pub const THUMB_PX: u32 = 128;
/// Thumbnails along one side of the atlas.
const THUMB_GRID: u32 = 8;
/// How many different thumbnails can be on screen at once.
pub const THUMB_SLOTS: usize = (THUMB_GRID * THUMB_GRID) as usize;
const THUMB_ATLAS: u32 = THUMB_GRID * THUMB_PX;

/// The pixels of one thumbnail slot. A new `version` makes the renderer upload them again.
#[derive(Clone, Debug)]
pub struct ThumbImage {
    pub version: u64,
    /// `THUMB_PX`² RGBA8.
    pub rgba: Arc<Vec<u8>>,
}

fn next_thumb_version() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Analytical SDF vector icons rendered cleanly at any DPI inside `UI_WGSL`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiIcon {
    Play = 1,
    Stop = 2,
    Cube = 3,
    Sphere = 4,
    Sun = 5,
    Graph = 6,
    Film = 7,
    Mountain = 8,
    Rocket = 9,
    Sliders = 10,
}

/// Single instanced 2D UI quad (either SDF rounded box, bitmap glyph, or SDF vector icon).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct UiQuadInstance {
    pub rect: [f32; 4],
    pub uv_rect: [f32; 4],
    pub color: [f32; 4],
    pub border_color: [f32; 4],
    /// `[corner_radius, border_width, is_text (0.0 | 1.0), 0.0]`
    pub params: [f32; 4],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiDrawBatch {
    pub clip: Option<[u32; 4]>,
    pub range: Range<u32>,
}

/// Deterministic 2D UI draw list consumed by [`UiRenderer`] and inspected by `--headless-ui-test`.
#[derive(Clone, Debug, Default)]
pub struct UiDrawList {
    pub instances: Vec<UiQuadInstance>,
    pub batches: Vec<UiDrawBatch>,
    pub current_clip: Option<[u32; 4]>,
    pub text_runs: usize,
    /// Thumbnail slots; they stay across frames.
    pub thumbs: Vec<Option<ThumbImage>>,
}

impl UiDrawList {
    pub fn clear(&mut self) {
        self.instances.clear();
        self.batches.clear();
        self.current_clip = None;
        self.text_runs = 0;
    }

    pub fn set_clip(&mut self, clip: Option<[u32; 4]>) {
        self.current_clip = clip;
    }

    fn push_instance(&mut self, inst: UiQuadInstance) {
        let idx = self.instances.len() as u32;
        self.instances.push(inst);
        if let Some(last) = self.batches.last_mut() {
            if last.clip == self.current_clip && last.range.end == idx {
                last.range.end = idx + 1;
                return;
            }
        }
        self.batches.push(UiDrawBatch {
            clip: self.current_clip,
            range: idx..(idx + 1),
        });
    }

    pub fn push_rect(
        &mut self,
        rect: [f32; 4],
        color: [f32; 4],
        border_color: [f32; 4],
        border_width: f32,
        corner_radius: f32,
    ) {
        if rect[2] <= 0.0 || rect[3] <= 0.0 {
            return;
        }
        self.push_instance(UiQuadInstance {
            rect,
            uv_rect: [0.0, 0.0, 0.0, 0.0],
            color,
            border_color,
            params: [corner_radius, border_width, 0.0, 0.0],
        });
    }

    /// Put a `THUMB_PX`² RGBA8 image into `slot`.
    pub fn set_thumbnail(&mut self, slot: usize, rgba: Vec<u8>) {
        assert!(slot < THUMB_SLOTS && rgba.len() == (THUMB_PX * THUMB_PX * 4) as usize);
        if self.thumbs.len() < THUMB_SLOTS {
            self.thumbs.resize(THUMB_SLOTS, None);
        }
        self.thumbs[slot] = Some(ThumbImage {
            version: next_thumb_version(),
            rgba: Arc::new(rgba),
        });
    }

    /// Draw the thumbnail held in `slot`.
    pub fn push_thumbnail(&mut self, rect: [f32; 4], slot: usize) {
        if rect[2] <= 0.0 || rect[3] <= 0.0 || slot >= THUMB_SLOTS {
            return;
        }
        let cell = 1.0 / THUMB_GRID as f32;
        let (col, row) = (slot as u32 % THUMB_GRID, slot as u32 / THUMB_GRID);
        // Half a texel in, so neighbouring slots never bleed into each other.
        let inset = 0.5 / THUMB_ATLAS as f32;
        self.push_instance(UiQuadInstance {
            rect,
            uv_rect: [
                col as f32 * cell + inset,
                row as f32 * cell + inset,
                (col + 1) as f32 * cell - inset,
                (row + 1) as f32 * cell - inset,
            ],
            color: [1.0; 4],
            border_color: [0.0; 4],
            params: [0.0, 0.0, 3.0, 0.0],
        });
    }

    /// A filled rectangle of panel size lies under the point.
    pub fn covers(&self, x: f32, y: f32) -> bool {
        self.instances.iter().any(|i| {
            let [rx, ry, w, h] = i.rect;
            i.params[2] == 0.0
                && i.color[3] > 0.3
                && w * h > 1600.0
                && x >= rx
                && x < rx + w
                && y >= ry
                && y < ry + h
        })
    }

    pub fn push_icon(&mut self, rect: [f32; 4], color: [f32; 4], icon: UiIcon) {
        if rect[2] <= 0.0 || rect[3] <= 0.0 {
            return;
        }
        self.push_instance(UiQuadInstance {
            rect,
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            color,
            border_color: [0.0; 4],
            params: [icon as u32 as f32, 0.0, 2.0, 0.0],
        });
    }

    pub fn push_text(&mut self, x: f32, y: f32, scale: f32, color: [f32; 4], text: &str) {
        if text.is_empty() || scale <= 0.0 {
            return;
        }
        self.text_runs += 1;
        let atlas = studio_font_atlas();
        let mut cursor_x = x;
        for ch in text.chars() {
            let code = ch as u32;
            let ascii = if (FIRST_ASCII as u32..=LAST_ASCII as u32).contains(&code) {
                code as u8
            } else {
                b'?'
            };
            let g = atlas.glyphs[(ascii - FIRST_ASCII) as usize];
            if g.w > 0.0 && g.h > 0.0 {
                let gx = (cursor_x + g.x_off * scale).round();
                let gy = (y + g.y_off * scale).round();
                self.push_instance(UiQuadInstance {
                    rect: [gx, gy, g.w * scale, g.h * scale],
                    uv_rect: g.uv_rect,
                    color,
                    border_color: [0.0; 4],
                    params: [0.0, 0.0, 1.0, 0.0],
                });
            }
            cursor_x += g.advance * scale;
        }
    }

    pub fn measure_text_width(text: &str, scale: f32) -> f32 {
        let atlas = studio_font_atlas();
        let mut width = 0.0f32;
        for ch in text.chars() {
            let code = ch as u32;
            let ascii = if (FIRST_ASCII as u32..=LAST_ASCII as u32).contains(&code) {
                code as u8
            } else {
                b'?'
            };
            width += atlas.glyphs[(ascii - FIRST_ASCII) as usize].advance * scale;
        }
        width
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct UiUniforms {
    screen_size: [f32; 4],
}

/// Self-contained instanced `wgpu 30` 2D UI renderer with SDF rounded boxes and 8x16 glyph atlas.
pub struct UiRenderer {
    uniform_buf: wgpu::Buffer,
    bgl: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    instance_buf: wgpu::Buffer,
    instance_capacity: usize,
    thumb_tex: wgpu::Texture,
    thumb_versions: [u64; THUMB_SLOTS],
}

impl UiRenderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, initial_format: wgpu::TextureFormat) -> Self {
        let font = studio_font_atlas();
        let atlas_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-studio-font-atlas"),
            size: wgpu::Extent3d {
                width: font.width,
                height: font.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &atlas_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &font.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(font.width),
                rows_per_image: Some(font.height),
            },
            wgpu::Extent3d {
                width: font.width,
                height: font.height,
                depth_or_array_layers: 1,
            },
        );
        let atlas_view = atlas_tex.create_view(&Default::default());
        let filter = if font.antialiased {
            wgpu::FilterMode::Linear
        } else {
            wgpu::FilterMode::Nearest
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-studio-font-sampler"),
            mag_filter: filter,
            min_filter: filter,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let thumb_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-studio-thumbnail-atlas"),
            size: wgpu::Extent3d {
                width: THUMB_ATLAS,
                height: THUMB_ATLAS,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let thumb_view = thumb_tex.create_view(&Default::default());
        let thumb_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-studio-thumbnail-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-studio-ui-uniforms"),
            size: std::mem::size_of::<UiUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-studio-ui-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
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

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-studio-ui-bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&thumb_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&thumb_sampler),
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-studio-ui-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-studio-ui-shader"),
            source: wgpu::ShaderSource::Wgsl(UI_WGSL.into()),
        });

        let instance_capacity = 4096usize;
        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-studio-ui-instances"),
            size: (instance_capacity * std::mem::size_of::<UiQuadInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut this = Self {
            uniform_buf,
            bgl,
            bind_group,
            pipelines: HashMap::new(),
            shader,
            pipeline_layout,
            instance_buf,
            instance_capacity,
            thumb_tex,
            thumb_versions: [0; THUMB_SLOTS],
        };
        this.ensure_pipeline(device, initial_format);
        this
    }

    fn ensure_pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        if self.pipelines.contains_key(&format) {
            return;
        }
        let attrs = [
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: 16,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: 32,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: 48,
                shader_location: 3,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: 64,
                shader_location: 4,
                format: wgpu::VertexFormat::Float32x4,
            },
        ];
        let pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-studio-ui-pipeline"),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<UiQuadInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs,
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
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        self.pipelines.insert(format, pipeline);
    }

    fn upload_thumbnails(&mut self, queue: &wgpu::Queue, draw_list: &UiDrawList) {
        for (slot, image) in draw_list.thumbs.iter().enumerate() {
            let Some(image) = image else { continue };
            if self.thumb_versions[slot] == image.version {
                continue;
            }
            self.thumb_versions[slot] = image.version;
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.thumb_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: (slot as u32 % THUMB_GRID) * THUMB_PX,
                        y: (slot as u32 / THUMB_GRID) * THUMB_PX,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &image.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(THUMB_PX * 4),
                    rows_per_image: Some(THUMB_PX),
                },
                wgpu::Extent3d {
                    width: THUMB_PX,
                    height: THUMB_PX,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        draw_list: &UiDrawList,
    ) {
        let (width, height) = size;
        if draw_list.instances.is_empty() || width == 0 || height == 0 {
            return;
        }
        self.ensure_pipeline(device, format);
        self.upload_thumbnails(queue, draw_list);
        let pipeline = &self.pipelines[&format];

        if draw_list.instances.len() > self.instance_capacity {
            let new_cap = draw_list.instances.len().next_power_of_two();
            self.instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-studio-ui-instances"),
                size: (new_cap * std::mem::size_of::<UiQuadInstance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.instance_capacity = new_cap;
        }

        let uniforms = UiUniforms {
            screen_size: [width as f32, height as f32, 0.0, 0.0],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&uniforms));
        queue.write_buffer(&self.instance_buf, 0, cast_slice(&draw_list.instances));

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-studio-ui-encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-studio-ui-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            let _ = &self.bgl;
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(0, self.instance_buf.slice(..));

            for batch in &draw_list.batches {
                let (cx, cy, cw, ch) = match batch.clip {
                    Some([x, y, w, h]) => {
                        let x0 = x.min(width);
                        let y0 = y.min(height);
                        let w0 = w.min(width.saturating_sub(x0));
                        let h0 = h.min(height.saturating_sub(y0));
                        if w0 == 0 || h0 == 0 {
                            continue;
                        }
                        (x0, y0, w0, h0)
                    }
                    None => (0, 0, width, height),
                };
                pass.set_scissor_rect(cx, cy, cw, ch);
                pass.draw(0..6, batch.range.clone());
            }
        }
        queue.submit([encoder.finish()]);
    }
}

const UI_WGSL: &str = r#"
struct UiUniforms {
    screen_size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_ui: UiUniforms;
@group(0) @binding(1) var u_font_tex: texture_2d<f32>;
@group(0) @binding(2) var u_font_samp: sampler;
@group(0) @binding(3) var u_thumb_tex: texture_2d<f32>;
@group(0) @binding(4) var u_thumb_samp: sampler;

struct InstIn {
    @location(0) rect: vec4<f32>,
    @location(1) uv_rect: vec4<f32>,
    @location(2) color: vec4<f32>,
    @location(3) border_color: vec4<f32>,
    @location(4) params: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local_px: vec2<f32>,
    @location(1) size_px: vec2<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) border_color: vec4<f32>,
    @location(5) params: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: InstIn) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0)
    );
    let c = corners[vid];
    let px = inst.rect.xy + c * inst.rect.zw;
    let ndc_x = (px.x / max(u_ui.screen_size.x, 1.0)) * 2.0 - 1.0;
    let ndc_y = 1.0 - (px.y / max(u_ui.screen_size.y, 1.0)) * 2.0;

    var out: VsOut;
    out.clip = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.local_px = c * inst.rect.zw;
    out.size_px = inst.rect.zw;
    out.uv = mix(inst.uv_rect.xy, inst.uv_rect.zw, c);
    out.color = inst.color;
    out.border_color = inst.border_color;
    out.params = inst.params;
    return out;
}

fn sd_rounded_box(p: vec2<f32>, half_b: vec2<f32>, r: f32) -> f32 {
    let rad = min(r, min(half_b.x, half_b.y));
    let q = abs(p) - half_b + vec2<f32>(rad, rad);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - rad;
}

fn eval_sdf_icon(uv: vec2<f32>, icon_id: i32) -> f32 {
    let p = uv * 2.0 - vec2<f32>(1.0);
    if icon_id == 1 {
        // Play triangle
        let d = max(max(abs(p.y) - (0.62 - p.x * 0.55), -p.x - 0.52), p.x - 0.62);
        return 1.0 - smoothstep(-0.08, 0.08, d);
    } else if icon_id == 2 {
        // Stop square
        let d = max(abs(p.x), abs(p.y)) - 0.52;
        return 1.0 - smoothstep(-0.08, 0.08, d);
    } else if icon_id == 4 || icon_id == 5 {
        // Sphere / Sun disk
        let d = length(p) - 0.56;
        return 1.0 - smoothstep(-0.08, 0.08, d);
    }
    // Generic diamond / node glyph for Cube/Graph/Film/Mountain/Rocket/Sliders
    let d = (abs(p.x) + abs(p.y)) - 0.68;
    return 1.0 - smoothstep(-0.08, 0.08, d);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (in.params.z > 2.5) {
        let t = textureSampleLevel(u_thumb_tex, u_thumb_samp, in.uv, 0.0);
        return vec4<f32>(t.rgb, t.a * in.color.a);
    }
    if (in.params.z > 1.5) {
        let a = eval_sdf_icon(in.uv, i32(in.params.x + 0.5));
        if (a <= 0.01) {
            discard;
        }
        return vec4<f32>(in.color.rgb, in.color.a * a);
    }
    if (in.params.z > 0.5) {
        let a = textureSample(u_font_tex, u_font_samp, in.uv).r;
        if (a <= 0.01) {
            discard;
        }
        return vec4<f32>(in.color.rgb, in.color.a * a);
    }
    let half_b = in.size_px * 0.5;
    let d = sd_rounded_box(in.local_px - half_b, half_b, in.params.x);
    let fill_alpha = 1.0 - smoothstep(-0.75, 0.75, d);
    if (fill_alpha <= 0.001) {
        discard;
    }
    let bw = max(in.params.y, 0.0);
    var col = in.color;
    if (bw > 0.0) {
        let border_mask = smoothstep(-bw - 0.75, -bw + 0.75, d);
        col = mix(in.color, in.border_color, border_mask * in.border_color.a);
    }
    return vec4<f32>(col.rgb, col.a * fill_alpha);
}
"#;

/// Build an R8Unorm 8x16 printable-ASCII (`0x20..=0x7E`) bitmap font atlas.
pub fn build_ascii_atlas_r8() -> Vec<u8> {
    let mut atlas = vec![0u8; (ATLAS_W * ATLAS_H) as usize];
    for code in FIRST_ASCII..=LAST_ASCII {
        let idx = (code - FIRST_ASCII) as u32;
        let cell_x = (idx % ATLAS_COLS) * GLYPH_W;
        let cell_y = (idx / ATLAS_COLS) * GLYPH_H;
        let rows8 = glyph_8x8(code);
        for (ry, &bits) in rows8.iter().enumerate() {
            // Stretch 8x8 cleanly into rows 2..14 of the 8x16 cell (1.5x/2x crisp IDE glyph)
            let y0 = cell_y + 2 + (ry as u32 * 3) / 2;
            let y1 = (y0 + 1).min(cell_y + GLYPH_H - 1);
            for cx in 0..8u32 {
                let on = ((bits >> (7 - cx)) & 1) != 0;
                if on {
                    atlas[(y0 * ATLAS_W + cell_x + cx) as usize] = 255;
                    atlas[(y1 * ATLAS_W + cell_x + cx) as usize] = 255;
                }
            }
        }
    }
    atlas
}

fn glyph_8x8(ch: u8) -> [u8; 8] {
    match ch {
        b' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'!' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x18, 0x00],
        b'"' => [0x66, 0x66, 0x24, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'#' => [0x24, 0x7E, 0x24, 0x24, 0x7E, 0x24, 0x00, 0x00],
        b'$' => [0x18, 0x3E, 0x58, 0x3C, 0x1A, 0x7C, 0x18, 0x00],
        b'%' => [0x62, 0x64, 0x08, 0x10, 0x26, 0x46, 0x00, 0x00],
        b'&' => [0x30, 0x48, 0x30, 0x54, 0x48, 0x34, 0x00, 0x00],
        b'\'' => [0x18, 0x18, 0x30, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'(' => [0x0C, 0x18, 0x30, 0x30, 0x30, 0x18, 0x0C, 0x00],
        b')' => [0x30, 0x18, 0x0C, 0x0C, 0x0C, 0x18, 0x30, 0x00],
        b'*' => [0x00, 0x42, 0x24, 0x7E, 0x24, 0x42, 0x00, 0x00],
        b'+' => [0x00, 0x18, 0x18, 0x7E, 0x18, 0x18, 0x00, 0x00],
        b',' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x30],
        b'-' => [0x00, 0x00, 0x00, 0x7E, 0x00, 0x00, 0x00, 0x00],
        b'.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x00],
        b'/' => [0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x00, 0x00],
        b'0' => [0x3C, 0x66, 0x6E, 0x76, 0x66, 0x66, 0x3C, 0x00],
        b'1' => [0x18, 0x38, 0x18, 0x18, 0x18, 0x18, 0x7E, 0x00],
        b'2' => [0x3C, 0x66, 0x06, 0x1C, 0x30, 0x60, 0x7E, 0x00],
        b'3' => [0x3C, 0x66, 0x06, 0x1C, 0x06, 0x66, 0x3C, 0x00],
        b'4' => [0x0C, 0x1C, 0x3C, 0x6C, 0x7E, 0x0C, 0x0C, 0x00],
        b'5' => [0x7E, 0x60, 0x7C, 0x06, 0x06, 0x66, 0x3C, 0x00],
        b'6' => [0x3C, 0x60, 0x7C, 0x66, 0x66, 0x66, 0x3C, 0x00],
        b'7' => [0x7E, 0x06, 0x0C, 0x18, 0x30, 0x30, 0x30, 0x00],
        b'8' => [0x3C, 0x66, 0x66, 0x3C, 0x66, 0x66, 0x3C, 0x00],
        b'9' => [0x3C, 0x66, 0x66, 0x3E, 0x06, 0x0C, 0x38, 0x00],
        b':' => [0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x00, 0x00],
        b';' => [0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x30, 0x00],
        b'<' => [0x0C, 0x18, 0x30, 0x60, 0x30, 0x18, 0x0C, 0x00],
        b'=' => [0x00, 0x00, 0x7E, 0x00, 0x7E, 0x00, 0x00, 0x00],
        b'>' => [0x30, 0x18, 0x0C, 0x06, 0x0C, 0x18, 0x30, 0x00],
        b'?' => [0x3C, 0x66, 0x0C, 0x18, 0x18, 0x00, 0x18, 0x00],
        b'@' => [0x3C, 0x66, 0x6E, 0x6A, 0x6E, 0x60, 0x3C, 0x00],
        b'A' => [0x18, 0x3C, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x00],
        b'B' => [0x7C, 0x66, 0x66, 0x7C, 0x66, 0x66, 0x7C, 0x00],
        b'C' => [0x3C, 0x66, 0x60, 0x60, 0x60, 0x66, 0x3C, 0x00],
        b'D' => [0x78, 0x6C, 0x66, 0x66, 0x66, 0x6C, 0x78, 0x00],
        b'E' => [0x7E, 0x60, 0x60, 0x7C, 0x60, 0x60, 0x7E, 0x00],
        b'F' => [0x7E, 0x60, 0x60, 0x7C, 0x60, 0x60, 0x60, 0x00],
        b'G' => [0x3C, 0x66, 0x60, 0x6E, 0x66, 0x66, 0x3E, 0x00],
        b'H' => [0x66, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x66, 0x00],
        b'I' => [0x3C, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3C, 0x00],
        b'J' => [0x1E, 0x0C, 0x0C, 0x0C, 0x6C, 0x6C, 0x38, 0x00],
        b'K' => [0x66, 0x6C, 0x78, 0x70, 0x78, 0x6C, 0x66, 0x00],
        b'L' => [0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x7E, 0x00],
        b'M' => [0x63, 0x77, 0x7F, 0x6B, 0x63, 0x63, 0x63, 0x00],
        b'N' => [0x66, 0x76, 0x7E, 0x7E, 0x6E, 0x66, 0x66, 0x00],
        b'O' => [0x3C, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        b'P' => [0x7C, 0x66, 0x66, 0x7C, 0x60, 0x60, 0x60, 0x00],
        b'Q' => [0x3C, 0x66, 0x66, 0x66, 0x6A, 0x6C, 0x36, 0x00],
        b'R' => [0x7C, 0x66, 0x66, 0x7C, 0x6C, 0x66, 0x66, 0x00],
        b'S' => [0x3C, 0x66, 0x60, 0x3C, 0x06, 0x66, 0x3C, 0x00],
        b'T' => [0x7E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        b'U' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        b'V' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x18, 0x00],
        b'W' => [0x63, 0x63, 0x63, 0x6B, 0x7F, 0x77, 0x63, 0x00],
        b'X' => [0x66, 0x66, 0x3C, 0x18, 0x3C, 0x66, 0x66, 0x00],
        b'Y' => [0x66, 0x66, 0x66, 0x3C, 0x18, 0x18, 0x18, 0x00],
        b'Z' => [0x7E, 0x06, 0x0C, 0x18, 0x30, 0x60, 0x7E, 0x00],
        b'[' => [0x3C, 0x30, 0x30, 0x30, 0x30, 0x30, 0x3C, 0x00],
        b'\\' => [0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x00, 0x00],
        b']' => [0x3C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x3C, 0x00],
        b'^' => [0x18, 0x3C, 0x66, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x7E, 0x00],
        b'`' => [0x30, 0x18, 0x0C, 0x00, 0x00, 0x00, 0x00, 0x00],
        b'a' => [0x00, 0x00, 0x3C, 0x06, 0x3E, 0x66, 0x3E, 0x00],
        b'b' => [0x60, 0x60, 0x7C, 0x66, 0x66, 0x66, 0x7C, 0x00],
        b'c' => [0x00, 0x00, 0x3C, 0x66, 0x60, 0x66, 0x3C, 0x00],
        b'd' => [0x06, 0x06, 0x3E, 0x66, 0x66, 0x66, 0x3E, 0x00],
        b'e' => [0x00, 0x00, 0x3C, 0x66, 0x7E, 0x60, 0x3C, 0x00],
        b'f' => [0x1C, 0x30, 0x7C, 0x30, 0x30, 0x30, 0x30, 0x00],
        b'g' => [0x00, 0x00, 0x3E, 0x66, 0x66, 0x3E, 0x06, 0x3C],
        b'h' => [0x60, 0x60, 0x7C, 0x66, 0x66, 0x66, 0x66, 0x00],
        b'i' => [0x18, 0x00, 0x38, 0x18, 0x18, 0x18, 0x3C, 0x00],
        b'j' => [0x0C, 0x00, 0x1C, 0x0C, 0x0C, 0x6C, 0x38, 0x00],
        b'k' => [0x60, 0x60, 0x66, 0x6C, 0x78, 0x6C, 0x66, 0x00],
        b'l' => [0x38, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3C, 0x00],
        b'm' => [0x00, 0x00, 0x66, 0x7F, 0x6B, 0x63, 0x63, 0x00],
        b'n' => [0x00, 0x00, 0x7C, 0x66, 0x66, 0x66, 0x66, 0x00],
        b'o' => [0x00, 0x00, 0x3C, 0x66, 0x66, 0x66, 0x3C, 0x00],
        b'p' => [0x00, 0x00, 0x7C, 0x66, 0x66, 0x7C, 0x60, 0x60],
        b'q' => [0x00, 0x00, 0x3E, 0x66, 0x66, 0x3E, 0x06, 0x06],
        b'r' => [0x00, 0x00, 0x7C, 0x66, 0x60, 0x60, 0x60, 0x00],
        b's' => [0x00, 0x00, 0x3E, 0x60, 0x3C, 0x06, 0x7C, 0x00],
        b't' => [0x30, 0x30, 0x7C, 0x30, 0x30, 0x30, 0x1C, 0x00],
        b'u' => [0x00, 0x00, 0x66, 0x66, 0x66, 0x66, 0x3E, 0x00],
        b'v' => [0x00, 0x00, 0x66, 0x66, 0x66, 0x3C, 0x18, 0x00],
        b'w' => [0x00, 0x00, 0x63, 0x63, 0x6B, 0x7F, 0x36, 0x00],
        b'x' => [0x00, 0x00, 0x66, 0x3C, 0x18, 0x3C, 0x66, 0x00],
        b'y' => [0x00, 0x00, 0x66, 0x66, 0x3E, 0x06, 0x3C, 0x00],
        b'z' => [0x00, 0x00, 0x7E, 0x0C, 0x18, 0x30, 0x7E, 0x00],
        b'{' => [0x0E, 0x18, 0x18, 0x70, 0x18, 0x18, 0x0E, 0x00],
        b'|' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        b'}' => [0x70, 0x18, 0x18, 0x0E, 0x18, 0x18, 0x70, 0x00],
        b'~' => [0x32, 0x4C, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        _ => [0x3C, 0x66, 0x0C, 0x18, 0x18, 0x00, 0x18, 0x00],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_atlas_covers_all_printable_glyphs() {
        let atlas = build_ascii_atlas_r8();
        assert_eq!(atlas.len(), (ATLAS_W * ATLAS_H) as usize);
        let non_zero = atlas.iter().filter(|&&b| b > 0).count();
        assert!(non_zero > 500, "expected populated bitmap glyphs, got {non_zero}");
    }

    #[test]
    fn segoe_ui_atlas_has_antialiased_glyphs() {
        let atlas = studio_font_atlas();
        assert!(atlas.width >= ATLAS_W && atlas.height >= ATLAS_H);
        let non_zero = atlas.pixels.iter().filter(|&&b| b > 0).count();
        assert!(non_zero > 1000, "expected populated Studio font atlas, got {non_zero}");
        let w = UiDrawList::measure_text_width("Aether Studio", 1.0);
        assert!(w > 40.0 && w < 200.0, "unexpected measured width {w}");
    }
}
