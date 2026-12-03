//! Aether Bindless Virtual Texturing (`vtex.rs`):
//! - Chunked `binding_array<texture_2d<f32>, 16>` physical atlas (`enable wgpu_binding_array;`)
//!   with non-bindless fallback when `TEXTURE_BINDING_ARRAY` is absent.
//! - `R32Uint` `Texture2DArray` software virtual page table (`(page_x, page_y, udim_layer, mip)`).
//! - Fixed 16 KiB (`4096 * u32`) `atomicCompareExchangeWeak` GPU feedback hash table + readback.
//! - Strict LRU page cache enforcing `resident_vram_bytes <= VTexBudgetConfig.max_vram_bytes` on every frame.

use crate::{
    asset_cook::{
        compress_rgb_f32_to_bc6h_ufloat, decode_bc6h_ufloat, decode_bc7_mode6,
        CookedUdimVirtualTexture, UdimTileCoord, VTexCookFormat, VTexPageEntry,
    },
    RenderError,
};
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::Mat4;
use half::f16;
use std::collections::HashMap;
use wgpu::util::DeviceExt;

pub const MAX_VTEX_ATLAS_CHUNKS: usize = 16;
pub const VTEX_FEEDBACK_CAPACITY: u32 = 4096;
const VTEX_FEEDBACK_BYTES: u64 = (VTEX_FEEDBACK_CAPACITY as u64) * 4;
const VTEX_TOTAL_FEEDBACK_VRAM: u64 = VTEX_FEEDBACK_BYTES * 2; // feedback_buf + feedback_readback_buf

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct VTexVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub tangent: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VTexBudgetConfig {
    pub max_vram_bytes: u64,
    pub page_size: u32,
    pub border_px: u32,
    pub max_mip_levels: u32,
    pub max_uploads_per_frame: u32,
    pub prefer_bc: bool,
}

impl Default for VTexBudgetConfig {
    fn default() -> Self {
        Self {
            max_vram_bytes: 64 * 1024 * 1024,
            page_size: 128,
            border_px: 4,
            max_mip_levels: 12,
            max_uploads_per_frame: 32,
            prefer_bc: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VTexHandle(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VTexPageKey {
    pub vtex_id: u32,
    pub udim_layer: u16,
    pub mip: u8,
    pub page_x: u16,
    pub page_y: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VTexStats {
    pub resident_pages: u32,
    pub max_physical_slots: u32,
    pub allocated_chunks: u32,
    pub physical_atlas_bytes: u64,
    pub page_table_bytes: u64,
    pub feedback_bytes: u64,
    pub resident_vram_bytes: u64,
    pub budget_vram_bytes: u64,
    pub cache_hits: u64,
    pub cache_misses: u64,
    pub evictions: u64,
    pub uploads_total: u64,
    pub last_frame_uploads: u32,
    pub last_frame_feedback_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct VTexPassUniformsGpu {
    view_proj: [[f32; 4]; 4],
    params0: [u32; 4], // x = vtex_id, y = page_size, z = border_px, w = mip_levels
    params1: [u32; 4], // x = tile_width, y = tile_height, z = max_pages_x, w = max_pages_y
}

struct PhysicalSlotLocation {
    chunk_idx: usize,
    tile_x: u16,
    tile_y: u16,
}

struct ResidentPageMeta {
    chunk_idx: usize,
    tile_x: u16,
    tile_y: u16,
    last_used_frame: u64,
}

struct AtlasChunk {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    format: wgpu::TextureFormat,
    cols: u32,
    rows: u32,
    width_px: u32,
    height_px: u32,
    vram_bytes: u64,
    /// `None` if free, `Some(key)` if occupied.
    slots: Vec<Option<VTexPageKey>>,
}

impl AtlasChunk {
    fn resident_count(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    fn first_free_slot(&self) -> Option<(usize, u16, u16)> {
        let idx = self.slots.iter().position(|s| s.is_none())?;
        let tx = (idx as u32 % self.cols) as u16;
        let ty = (idx as u32 / self.cols) as u16;
        Some((idx, tx, ty))
    }
}

struct RegisteredVTex {
    cooked: CookedUdimVirtualTexture,
    layer_base: u16,
    udim_to_layer: HashMap<u16, u16>,
    page_index: HashMap<(u16, u8, u16, u16), usize>,
    udim_lut_buf: wgpu::Buffer,
}

const VTEX_PASS_COMMON_WGSL: &str = r#"
struct VTexPassUniforms {
    view_proj: mat4x4<f32>,
    params0: vec4<u32>, // x = vtex_id, y = page_size, z = border_px, w = mip_levels
    params1: vec4<u32>, // x = tile_width, y = tile_height, z = max_pages_x, w = max_pages_y
};

@group(0) @binding(0) var<storage, read> u: VTexPassUniforms;
@group(0) @binding(1) var page_table: texture_2d_array<u32>;
@group(0) @binding(2) var vtex_sampler: sampler;
@group(0) @binding(3) var<storage, read> chunk_metas: array<vec4<u32>, 16>;
@group(0) @binding(4) var<storage, read> udim_lut: array<u32, 99>;
@group(0) @binding(5) var<storage, read_write> feedback_slots: array<atomic<u32>>;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(13) uv: vec2<f32>,
    @location(14) tangent: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) normal: vec3<f32>,
};

@vertex
fn vs_vtex(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip = u.view_proj * vec4<f32>(in.position, 1.0);
    out.uv = in.uv;
    out.normal = in.normal;
    return out;
}

fn vtex_emit_feedback(key: u32) {
    let mask = 4095u;
    var idx = (key * 0x9E3779B1u) & mask;
    for (var probe = 0u; probe < 8u; probe = probe + 1u) {
        let res = atomicCompareExchangeWeak(&feedback_slots[idx], 0u, key);
        if res.exchanged || res.old_value == key {
            break;
        }
        idx = (idx + 1u) & mask;
    }
}

@fragment
fn fs_vtex(in: VsOut) -> @location(0) vec4<f32> {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);

    let tile_u = u32(clamp(floor(in.uv.x), 0.0, 9.0));
    let tile_v = u32(clamp(floor(in.uv.y), 0.0, 9.0));
    let udim_off = min(tile_u + tile_v * 10u, 98u);
    let udim_layer = udim_lut[udim_off];
    if udim_layer == 0xFFFFFFFFu {
        return vec4<f32>(0.05, 0.02, 0.08, 1.0);
    }

    let local_uv = clamp(in.uv - vec2<f32>(f32(tile_u), f32(tile_v)), vec2<f32>(0.0), vec2<f32>(0.999999));
    let tile_w = f32(max(u.params1.x, 1u));
    let tile_h = f32(max(u.params1.y, 1u));
    let rho = max(
        length(uv_dx * vec2<f32>(tile_w, tile_h)),
        length(uv_dy * vec2<f32>(tile_w, tile_h))
    );
    let max_mip = u.params0.w - 1u;
    let desired_mip = u32(clamp(floor(log2(max(rho, 1.0))), 0.0, f32(max_mip)));

    let page_size = u.params0.y;
    let border_px = u.params0.z;
    let mip_w_d = max(u.params1.x >> desired_mip, 1u);
    let mip_h_d = max(u.params1.y >> desired_mip, 1u);
    let pages_x_d = (mip_w_d + page_size - 1u) / page_size;
    let pages_y_d = (mip_h_d + page_size - 1u) / page_size;
    let px_d = min(u32(local_uv.x * f32(mip_w_d)) / page_size, pages_x_d - 1u);
    let py_d = min(u32(local_uv.y * f32(mip_h_d)) / page_size, pages_y_d - 1u);

    let fb_key = 0x80000000u
        | ((udim_layer & 0x3FFu) << 21u)
        | ((desired_mip & 0xFu) << 17u)
        | ((py_d & 0x1FFu) << 8u)
        | (px_d & 0xFFu);
    vtex_emit_feedback(fb_key);

    let page_table_mips = u.params1.z;
    var found = false;
    var sampled = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    for (var m = desired_mip; m <= max_mip; m = m + 1u) {
        let mip_w = max(u.params1.x >> m, 1u);
        let mip_h = max(u.params1.y >> m, 1u);
        let pages_x = (mip_w + page_size - 1u) / page_size;
        let pages_y = (mip_h + page_size - 1u) / page_size;
        let px = min(u32(local_uv.x * f32(mip_w)) / page_size, pages_x - 1u);
        let py = min(u32(local_uv.y * f32(mip_h)) / page_size, pages_y - 1u);
        let pt_layer = i32(udim_layer * page_table_mips + m);
        let entry = textureLoad(page_table, vec2<i32>(i32(px), i32(py)), pt_layer, 0).r;
        if (entry & 0x80000000u) != 0u {
            let chunk_idx = (entry >> 27u) & 0xFu;
            let tile_x = (entry >> 19u) & 0xFFu;
            let tile_y = (entry >> 11u) & 0xFFu;
            let padded_tile = page_size + border_px * 2u;
            let page_origin_x = f32(px * page_size);
            let page_origin_y = f32(py * page_size);
            let eff_w = f32(min(page_size, mip_w - px * page_size));
            let eff_h = f32(min(page_size, mip_h - py * page_size));
            let in_page_x = clamp(local_uv.x * f32(mip_w) - page_origin_x, 0.0, eff_w);
            let in_page_y = clamp(local_uv.y * f32(mip_h) - page_origin_y, 0.0, eff_h);
            let phys_px_x = f32(tile_x * padded_tile + border_px) + in_page_x;
            let phys_px_y = f32(tile_y * padded_tile + border_px) + in_page_y;
            let cm = chunk_metas[min(chunk_idx, 15u)];
            let phys_uv = vec2<f32>(phys_px_x / f32(max(cm.x, 1u)), phys_px_y / f32(max(cm.y, 1u)));
            sampled = vtex_sample_atlas(chunk_idx, phys_uv);
            found = true;
            break;
        }
    }

    if !found {
        return vec4<f32>(0.02, 0.02, 0.02, 1.0);
    }
    return sampled;
}
"#;

fn build_vtex_shader_wgsl(hardware_bindless: bool) -> String {
    if hardware_bindless {
        format!(
            "enable wgpu_binding_array;\n\
            @group(0) @binding(6) var vtex_atlases: binding_array<texture_2d<f32>, {MAX_VTEX_ATLAS_CHUNKS}>;\n\
            fn vtex_sample_atlas(chunk_idx: u32, phys_uv: vec2<f32>) -> vec4<f32> {{\n\
                return textureSampleLevel(vtex_atlases[min(chunk_idx, 15u)], vtex_sampler, phys_uv, 0.0);\n\
            }}\n\
            {VTEX_PASS_COMMON_WGSL}"
        )
    } else {
        format!(
            "@group(0) @binding(6) var vtex_atlas0: texture_2d<f32>;\n\
            @group(0) @binding(7) var vtex_atlas1: texture_2d<f32>;\n\
            @group(0) @binding(8) var vtex_atlas2: texture_2d<f32>;\n\
            @group(0) @binding(9) var vtex_atlas3: texture_2d<f32>;\n\
            fn vtex_sample_atlas(chunk_idx: u32, phys_uv: vec2<f32>) -> vec4<f32> {{\n\
                let s0 = textureSampleLevel(vtex_atlas0, vtex_sampler, phys_uv, 0.0);\n\
                let s1 = textureSampleLevel(vtex_atlas1, vtex_sampler, phys_uv, 0.0);\n\
                let s2 = textureSampleLevel(vtex_atlas2, vtex_sampler, phys_uv, 0.0);\n\
                let s3 = textureSampleLevel(vtex_atlas3, vtex_sampler, phys_uv, 0.0);\n\
                let c = chunk_idx & 3u;\n\
                return select(select(s0, s1, c == 1u), select(s2, s3, c == 3u), c >= 2u);\n\
            }}\n\
            {VTEX_PASS_COMMON_WGSL}"
        )
    }
}

fn supports_vtex_bindless(device: &wgpu::Device) -> bool {
    let req = wgpu::Features::TEXTURE_BINDING_ARRAY
        | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING;
    let limits = device.limits();
    device.features().contains(req)
        && limits.max_binding_array_elements_per_shader_stage >= MAX_VTEX_ATLAS_CHUNKS as u32
        && limits.max_sampled_textures_per_shader_stage >= (MAX_VTEX_ATLAS_CHUNKS as u32 + 2)
}

fn compute_page_table_bytes(pages_x: u32, pages_y: u32, layers: u32, mips: u32) -> u64 {
    u64::from(pages_x.max(1))
        * u64::from(pages_y.max(1))
        * u64::from(layers.max(1))
        * u64::from(mips.max(1))
        * 4
}

fn pack_page_table_entry(chunk_idx: usize, tile_x: u16, tile_y: u16, mip: u8) -> u32 {
    0x8000_0000u32
        | (((chunk_idx as u32) & 0xFu32) << 27)
        | ((u32::from(tile_x) & 0xFFu32) << 19)
        | ((u32::from(tile_y) & 0xFFu32) << 11)
        | (u32::from(mip) & 0x7FFu32)
}

fn decode_feedback_key(key: u32) -> Option<(u16, u8, u16, u16)> {
    if (key & 0x8000_0000u32) == 0 {
        return None;
    }
    let udim_layer = ((key >> 21) & 0x3FF) as u16;
    let mip = ((key >> 17) & 0xF) as u8;
    let page_y = ((key >> 8) & 0x1FF) as u16;
    let page_x = (key & 0xFF) as u16;
    Some((udim_layer, mip, page_x, page_y))
}

/// Bindless UDIM Virtual Texturing GPU runtime with strict VRAM budgeting and LRU streaming.
pub struct VTexGpu {
    config: VTexBudgetConfig,
    has_bc: bool,
    hardware_bindless: bool,
    chunks: Vec<AtlasChunk>,
    resident_pages: HashMap<VTexPageKey, ResidentPageMeta>,
    layer_owner: Vec<(u32, u16)>, // global udim_layer -> (vtex_id, udim_id)
    textures: Vec<RegisteredVTex>,
    page_table_tex: wgpu::Texture,
    page_table_view: wgpu::TextureView,
    page_table_pages_x: u32,
    page_table_pages_y: u32,
    page_table_layers: u32,
    page_table_mips: u32,
    page_table_bytes: u64,
    _dummy_tex: wgpu::Texture,
    dummy_view: wgpu::TextureView,
    feedback_buf: wgpu::Buffer,
    feedback_readback_buf: wgpu::Buffer,
    zeros_feedback: Vec<u8>,
    pass_uniform_buf: wgpu::Buffer,
    chunk_metas_buf: wgpu::Buffer,
    sampler: wgpu::Sampler,
    bgl: wgpu::BindGroupLayout,
    shader: wgpu::ShaderModule,
    pl: wgpu::PipelineLayout,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    probe_tex: Option<(wgpu::Texture, wgpu::TextureView, u32, u32, wgpu::TextureFormat)>,
    current_frame: u64,
    stats: VTexStats,
}

impl VTexGpu {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, config: VTexBudgetConfig) -> Result<Self, RenderError> {
        if config.page_size < 16 || !config.page_size.is_multiple_of(4) || !config.border_px.is_multiple_of(4) {
            return Err(RenderError::Geometry("VTexBudgetConfig page_size/border_px must be multiples of 4 (page_size >= 16)"));
        }
        if config.max_vram_bytes <= VTEX_TOTAL_FEEDBACK_VRAM + 1024 {
            return Err(RenderError::Geometry("VTexBudgetConfig.max_vram_bytes too small for feedback buffers"));
        }

        let has_bc = device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC) && config.prefer_bc;
        let hardware_bindless = supports_vtex_bindless(device);

        let page_table_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-vtex-pagetable"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let page_table_view = page_table_tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let page_table_bytes = compute_page_table_bytes(1, 1, 1, 1);

        let dummy_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-vtex-dummy"),
            size: wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &dummy_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[0u8; 64],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(16),
                rows_per_image: Some(4),
            },
            wgpu::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
        );
        let dummy_view = dummy_tex.create_view(&Default::default());

        let feedback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vtex-feedback"),
            size: VTEX_FEEDBACK_BYTES,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let feedback_readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vtex-feedback-rb"),
            size: VTEX_FEEDBACK_BYTES,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let pass_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vtex-pass-u"),
            size: std::mem::size_of::<VTexPassUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let chunk_metas_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vtex-chunk-metas"),
            size: (MAX_VTEX_ATLAS_CHUNKS * 16) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-vtex-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let mut entries = vec![
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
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
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ];
        if hardware_bindless {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: std::num::NonZeroU32::new(MAX_VTEX_ATLAS_CHUNKS as u32),
            });
        } else {
            for b in 6..10u32 {
                entries.push(wgpu::BindGroupLayoutEntry {
                    binding: b,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                });
            }
        }
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-vtex-bgl"),
            entries: &entries,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-vtex-wgsl"),
            source: wgpu::ShaderSource::Wgsl(build_vtex_shader_wgsl(hardware_bindless).into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-vtex-pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let initial_vram = page_table_bytes + VTEX_TOTAL_FEEDBACK_VRAM;
        Ok(Self {
            config,
            has_bc,
            hardware_bindless,
            chunks: Vec::new(),
            resident_pages: HashMap::new(),
            layer_owner: Vec::new(),
            textures: Vec::new(),
            page_table_tex,
            page_table_view,
            page_table_pages_x: 1,
            page_table_pages_y: 1,
            page_table_layers: 1,
            page_table_mips: 1,
            page_table_bytes,
            _dummy_tex: dummy_tex,
            dummy_view,
            feedback_buf,
            feedback_readback_buf,
            zeros_feedback: vec![0u8; VTEX_FEEDBACK_BYTES as usize],
            pass_uniform_buf,
            chunk_metas_buf,
            sampler,
            bgl,
            shader,
            pl,
            pipelines: HashMap::new(),
            probe_tex: None,
            current_frame: 0,
            stats: VTexStats {
                page_table_bytes,
                feedback_bytes: VTEX_TOTAL_FEEDBACK_VRAM,
                resident_vram_bytes: initial_vram,
                budget_vram_bytes: config.max_vram_bytes,
                ..Default::default()
            },
        })
    }

    pub fn config(&self) -> VTexBudgetConfig {
        self.config
    }

    pub fn tracked_vram_bytes(&self) -> u64 {
        self.stats.resident_vram_bytes
    }

    pub fn stats(&self) -> VTexStats {
        self.stats
    }

    fn physical_atlas_bytes(&self) -> u64 {
        self.chunks.iter().map(|c| c.vram_bytes).sum()
    }

    fn refresh_stats_vram(&mut self) {
        let phys = self.physical_atlas_bytes();
        let slots: u32 = self.chunks.iter().map(|c| c.slots.len() as u32).sum();
        self.stats.resident_pages = self.resident_pages.len() as u32;
        self.stats.max_physical_slots = slots;
        self.stats.allocated_chunks = self.chunks.len() as u32;
        self.stats.physical_atlas_bytes = phys;
        self.stats.page_table_bytes = self.page_table_bytes;
        self.stats.feedback_bytes = VTEX_TOTAL_FEEDBACK_VRAM;
        self.stats.resident_vram_bytes = phys + self.page_table_bytes + VTEX_TOTAL_FEEDBACK_VRAM;
        self.stats.budget_vram_bytes = self.config.max_vram_bytes;
    }

    pub fn register_udim_virtual_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cooked: CookedUdimVirtualTexture,
    ) -> Result<VTexHandle, RenderError> {
        if cooked.desc.page_size != self.config.page_size || cooked.desc.border_px != self.config.border_px {
            return Err(RenderError::Geometry("Cooked UDIM tile/border size does not match VTexBudgetConfig"));
        }
        if cooked.desc.udims.is_empty() {
            return Err(RenderError::Geometry("Cooked UDIM virtual texture has no UDIM tiles"));
        }
        let vtex_id = self.textures.len() as u32;
        let layer_base = self.layer_owner.len() as u16;
        let new_layers = self.layer_owner.len() as u32 + cooked.desc.udims.len() as u32;
        if new_layers > 1024 {
            return Err(RenderError::Geometry("Exceeded 1024 total UDIM layers"));
        }
        let tex_pages_x = cooked.desc.tile_width.div_ceil(self.config.page_size);
        let tex_pages_y = cooked.desc.tile_height.div_ceil(self.config.page_size);
        let new_pages_x = self.page_table_pages_x.max(tex_pages_x);
        let new_pages_y = self.page_table_pages_y.max(tex_pages_y);
        let new_mips = self.page_table_mips.max(cooked.desc.mip_levels);
        let max_array_layers = device.limits().max_texture_array_layers;
        if new_layers.saturating_mul(new_mips) > max_array_layers {
            return Err(RenderError::Geometry(
                "VTex page table array layers exceed device max_texture_array_layers limit",
            ));
        }
        let new_pt_bytes = compute_page_table_bytes(new_pages_x, new_pages_y, new_layers, new_mips);
        let min_tile_bytes = cooked.desc.format.bytes_per_tile(
            self.config.page_size + self.config.border_px * 2,
            self.has_bc,
        );
        if new_pt_bytes + VTEX_TOTAL_FEEDBACK_VRAM + min_tile_bytes > self.config.max_vram_bytes {
            return Err(RenderError::Geometry(
                "VTex VRAM budget exceeded by page table and minimum physical tile",
            ));
        }

        // Rebuild page table texture if dimensions/layers/mips grew.
        self.page_table_pages_x = new_pages_x;
        self.page_table_pages_y = new_pages_y;
        self.page_table_layers = new_layers;
        self.page_table_mips = new_mips;
        self.page_table_bytes = new_pt_bytes;

        // Enforce hard budget if existing physical chunks + new page table exceed max_vram_bytes.
        while self.physical_atlas_bytes() + self.page_table_bytes + VTEX_TOTAL_FEEDBACK_VRAM
            > self.config.max_vram_bytes
        {
            if !self.drop_one_chunk() {
                return Err(RenderError::Geometry("VTex VRAM budget exceeded"));
            }
        }

        self.page_table_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-vtex-pagetable"),
            size: wgpu::Extent3d {
                width: new_pages_x,
                height: new_pages_y,
                depth_or_array_layers: new_layers * new_mips,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.page_table_view = self.page_table_tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });

        // Re-populate existing resident page table entries into the resized texture.
        for (&key, meta) in &self.resident_pages {
            let entry = pack_page_table_entry(meta.chunk_idx, meta.tile_x, meta.tile_y, key.mip);
            Self::write_page_table_entry(
                queue,
                &self.page_table_tex,
                self.page_table_mips,
                key.udim_layer,
                key.mip,
                key.page_x,
                key.page_y,
                entry,
            );
        }

        let mut udim_lut = [u32::MAX; 99];
        let mut udim_to_layer = HashMap::new();
        for (i, &udim) in cooked.desc.udims.iter().enumerate() {
            let layer = layer_base + i as u16;
            self.layer_owner.push((vtex_id, udim));
            udim_to_layer.insert(udim, layer);
            if let Ok(coord) = UdimTileCoord::from_udim_id(udim) {
                let off = usize::from(coord.u_tile) + usize::from(coord.v_tile) * 10;
                if off < udim_lut.len() {
                    udim_lut[off] = u32::from(layer);
                }
            }
        }
        let udim_lut_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vtex-udim-lut"),
            contents: cast_slice(&udim_lut),
            usage: wgpu::BufferUsages::STORAGE,
        });

        let mut page_index = HashMap::with_capacity(cooked.desc.pages.len());
        for (idx, p) in cooked.desc.pages.iter().enumerate() {
            page_index.insert((p.udim, p.mip, p.page_x, p.page_y), idx);
        }

        self.textures.push(RegisteredVTex {
            cooked,
            layer_base,
            udim_to_layer,
            page_index,
            udim_lut_buf,
        });
        self.refresh_stats_vram();
        Ok(VTexHandle(vtex_id))
    }

    #[allow(clippy::too_many_arguments)]
    fn write_page_table_entry(
        queue: &wgpu::Queue,
        tex: &wgpu::Texture,
        page_table_mips: u32,
        udim_layer: u16,
        mip: u8,
        page_x: u16,
        page_y: u16,
        val: u32,
    ) {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: u32::from(page_x),
                    y: u32::from(page_y),
                    z: u32::from(udim_layer) * page_table_mips + u32::from(mip),
                },
                aspect: wgpu::TextureAspect::All,
            },
            &val.to_le_bytes(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
    }

    fn drop_one_chunk(&mut self) -> bool {
        let Some(pos) = self.chunks.iter().position(|c| c.resident_count() == 0).or_else(|| {
            if self.chunks.is_empty() {
                None
            } else {
                Some(self.chunks.len() - 1)
            }
        }) else {
            return false;
        };
        let chunk = self.chunks.remove(pos);
        for key in chunk.slots.into_iter().flatten() {
            self.resident_pages.remove(&key);
            self.stats.evictions += 1;
        }
        // Re-index chunk_idx in resident_pages if any chunk shifted.
        for meta in self.resident_pages.values_mut() {
            if meta.chunk_idx > pos {
                meta.chunk_idx -= 1;
            }
        }
        self.refresh_stats_vram();
        true
    }

    fn shift_resident_chunks_and_sync_page_table(
        queue: &wgpu::Queue,
        page_table_tex: &wgpu::Texture,
        page_table_mips: u32,
        resident_pages: &mut HashMap<VTexPageKey, ResidentPageMeta>,
        removed_idx: usize,
    ) {
        for (&key, meta) in resident_pages.iter_mut() {
            if meta.chunk_idx > removed_idx {
                meta.chunk_idx -= 1;
                let entry = pack_page_table_entry(meta.chunk_idx, meta.tile_x, meta.tile_y, key.mip);
                Self::write_page_table_entry(
                    queue,
                    page_table_tex,
                    page_table_mips,
                    key.udim_layer,
                    key.mip,
                    key.page_x,
                    key.page_y,
                    entry,
                );
            }
        }
    }

    fn allocate_chunk(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cook_fmt: VTexCookFormat,
    ) -> Option<usize> {
        let max_chunks = if self.hardware_bindless {
            MAX_VTEX_ATLAS_CHUNKS
        } else {
            4
        };
        if self.chunks.len() >= max_chunks {
            // Try dropping an empty chunk of another format first.
            if let Some(empty_idx) = self.chunks.iter().position(|c| c.resident_count() == 0) {
                self.chunks.remove(empty_idx);
                Self::shift_resident_chunks_and_sync_page_table(
                    queue,
                    &self.page_table_tex,
                    self.page_table_mips,
                    &mut self.resident_pages,
                    empty_idx,
                );
                self.refresh_stats_vram();
            } else {
                return None;
            }
        }
        let padded_tile = self.config.page_size + self.config.border_px * 2;
        let tile_bytes = cook_fmt.bytes_per_tile(padded_tile, self.has_bc);
        while self.physical_atlas_bytes() + self.page_table_bytes + VTEX_TOTAL_FEEDBACK_VRAM + tile_bytes
            > self.config.max_vram_bytes
        {
            if let Some(empty_idx) = self.chunks.iter().position(|c| c.resident_count() == 0) {
                self.chunks.remove(empty_idx);
                Self::shift_resident_chunks_and_sync_page_table(
                    queue,
                    &self.page_table_tex,
                    self.page_table_mips,
                    &mut self.resident_pages,
                    empty_idx,
                );
                self.refresh_stats_vram();
            } else {
                break;
            }
        }
        let used = self.physical_atlas_bytes() + self.page_table_bytes + VTEX_TOTAL_FEEDBACK_VRAM;
        let remaining = self.config.max_vram_bytes.saturating_sub(used);
        if remaining < tile_bytes {
            return None;
        }
        let max_tiles = (remaining / tile_bytes) as u32;
        let (cols, rows) = if max_tiles >= 16 {
            // Prefer 4x4 if we can still fit multiple chunks or remaining fits nicely; if tight budget (< 4 chunks), use 2x2 so multiple formats/chunks fit.
            if max_tiles >= 32 {
                (4u32, 4u32)
            } else if max_tiles >= 4 {
                (2u32, 2u32)
            } else {
                (max_tiles, 1u32)
            }
        } else if max_tiles >= 4 {
            (2, 2)
        } else if max_tiles >= 2 {
            (2, 1)
        } else {
            (1, 1)
        };
        let chunk_vram = u64::from(cols * rows) * tile_bytes;
        let wgpu_fmt = cook_fmt.to_wgpu(self.has_bc);
        let width_px = cols * padded_tile;
        let height_px = rows * padded_tile;
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-vtex-atlas-chunk"),
            size: wgpu::Extent3d {
                width: width_px,
                height: height_px,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu_fmt,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let idx = self.chunks.len();
        self.chunks.push(AtlasChunk {
            tex,
            view,
            format: wgpu_fmt,
            cols,
            rows,
            width_px,
            height_px,
            vram_bytes: chunk_vram,
            slots: vec![None; (cols * rows) as usize],
        });
        self.refresh_stats_vram();
        Some(idx)
    }

    fn acquire_physical_slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cook_fmt: VTexCookFormat,
    ) -> Option<PhysicalSlotLocation> {
        let target_wgpu_fmt = cook_fmt.to_wgpu(self.has_bc);
        // 1. Free slot in existing matching-format chunk
        for (ci, c) in self.chunks.iter().enumerate() {
            if c.format == target_wgpu_fmt {
                if let Some((_, tx, ty)) = c.first_free_slot() {
                    return Some(PhysicalSlotLocation {
                        chunk_idx: ci,
                        tile_x: tx,
                        tile_y: ty,
                    });
                }
            }
        }
        // 2. Allocate new chunk if budget permits
        if let Some(ci) = self.allocate_chunk(device, queue, cook_fmt) {
            if let Some((_, tx, ty)) = self.chunks[ci].first_free_slot() {
                return Some(PhysicalSlotLocation {
                    chunk_idx: ci,
                    tile_x: tx,
                    tile_y: ty,
                });
            }
        }
        // 3. Evict coldest LRU resident page from matching-format chunk
        let victim_key = self
            .resident_pages
            .iter()
            .filter(|(_, m)| self.chunks[m.chunk_idx].format == target_wgpu_fmt)
            .min_by_key(|(_, m)| m.last_used_frame)
            .map(|(&k, _)| k);
        if let Some(vk) = victim_key {
            let meta = self.resident_pages.remove(&vk)?;
            let slot_idx = usize::from(meta.tile_y) * self.chunks[meta.chunk_idx].cols as usize
                + usize::from(meta.tile_x);
            self.chunks[meta.chunk_idx].slots[slot_idx] = None;
            Self::write_page_table_entry(
                queue,
                &self.page_table_tex,
                self.page_table_mips,
                vk.udim_layer,
                vk.mip,
                vk.page_x,
                vk.page_y,
                0,
            );
            self.stats.evictions += 1;
            self.refresh_stats_vram();
            return Some(PhysicalSlotLocation {
                chunk_idx: meta.chunk_idx,
                tile_x: meta.tile_x,
                tile_y: meta.tile_y,
            });
        }
        // 4. Cross-format eviction: evict all pages in the chunk containing the coldest LRU page,
        //    drop that chunk to reclaim VRAM & chunk slot (updating shifted page table entries),
        //    then allocate a chunk for `cook_fmt`.
        while let Some(coldest_chunk) = self
            .resident_pages
            .values()
            .min_by_key(|m| m.last_used_frame)
            .map(|m| m.chunk_idx)
        {
            let keys_in_chunk: Vec<VTexPageKey> = self.chunks[coldest_chunk]
                .slots
                .iter()
                .flatten()
                .copied()
                .collect();
            for vk in keys_in_chunk {
                self.resident_pages.remove(&vk);
                Self::write_page_table_entry(
                    queue,
                    &self.page_table_tex,
                    self.page_table_mips,
                    vk.udim_layer,
                    vk.mip,
                    vk.page_x,
                    vk.page_y,
                    0,
                );
                self.stats.evictions += 1;
            }
            self.chunks.remove(coldest_chunk);
            Self::shift_resident_chunks_and_sync_page_table(
                queue,
                &self.page_table_tex,
                self.page_table_mips,
                &mut self.resident_pages,
                coldest_chunk,
            );
            self.refresh_stats_vram();
            if let Some(ci) = self.allocate_chunk(device, queue, cook_fmt) {
                if let Some((_, tx, ty)) = self.chunks[ci].first_free_slot() {
                    return Some(PhysicalSlotLocation {
                        chunk_idx: ci,
                        tile_x: tx,
                        tile_y: ty,
                    });
                }
            }
        }
        None
    }

    fn upload_page_into_slot(
        &mut self,
        queue: &wgpu::Queue,
        key: VTexPageKey,
        entry: VTexPageEntry,
        raw_bytes: &[u8],
        cook_fmt: VTexCookFormat,
        loc: &PhysicalSlotLocation,
    ) {
        let padded_tile = self.config.page_size + self.config.border_px * 2;
        let ox = u32::from(loc.tile_x) * padded_tile;
        let oy = u32::from(loc.tile_y) * padded_tile;
        let target_fmt = self.chunks[loc.chunk_idx].format;

        let (upload_buf, bytes_per_row, rows_per_image): (std::borrow::Cow<'_, [u8]>, u32, u32) =
            match (cook_fmt, target_fmt) {
                (
                    VTexCookFormat::Bc7RgbaUnormSrgb | VTexCookFormat::Bc7RgbaUnorm,
                    wgpu::TextureFormat::Bc7RgbaUnormSrgb | wgpu::TextureFormat::Bc7RgbaUnorm,
                )
                | (VTexCookFormat::Bc6hRgbUfloat, wgpu::TextureFormat::Bc6hRgbUfloat) => {
                    let bw = entry.pixel_w.div_ceil(4);
                    let bh = entry.pixel_h.div_ceil(4);
                    (std::borrow::Cow::Borrowed(raw_bytes), bw * 16, bh)
                }
                (
                    VTexCookFormat::Bc7RgbaUnormSrgb | VTexCookFormat::Bc7RgbaUnorm,
                    wgpu::TextureFormat::Rgba8UnormSrgb | wgpu::TextureFormat::Rgba8Unorm,
                ) => {
                    let rgba = decode_bc7_mode6(entry.pixel_w, entry.pixel_h, raw_bytes);
                    (
                        std::borrow::Cow::Owned(rgba),
                        entry.pixel_w * 4,
                        entry.pixel_h,
                    )
                }
                (VTexCookFormat::Bc6hRgbUfloat, wgpu::TextureFormat::Rgba16Float) => {
                    let rgb = decode_bc6h_ufloat(entry.pixel_w, entry.pixel_h, raw_bytes);
                    let px_cnt = (entry.pixel_w as usize) * (entry.pixel_h as usize);
                    let mut rgba16 = Vec::with_capacity(px_cnt * 4);
                    let one = f16::from_f32(1.0).to_bits();
                    for i in 0..px_cnt {
                        let s = i * 3;
                        rgba16.push(f16::from_f32(rgb[s]).to_bits());
                        rgba16.push(f16::from_f32(rgb[s + 1]).to_bits());
                        rgba16.push(f16::from_f32(rgb[s + 2]).to_bits());
                        rgba16.push(one);
                    }
                    (
                        std::borrow::Cow::Owned(cast_slice(&rgba16).to_vec()),
                        entry.pixel_w * 8,
                        entry.pixel_h,
                    )
                }
                (_, wgpu::TextureFormat::Rgba16Float) => (
                    std::borrow::Cow::Borrowed(raw_bytes),
                    entry.pixel_w * 8,
                    entry.pixel_h,
                ),
                (_, wgpu::TextureFormat::Bc6hRgbUfloat) => {
                    // Unlikely: non-BC cooked HDR uploaded to BC6H chunk
                    let f16_slice: &[u16] = cast_slice(raw_bytes);
                    let px_cnt = (entry.pixel_w as usize) * (entry.pixel_h as usize);
                    let mut rgb = Vec::with_capacity(px_cnt * 3);
                    for i in 0..px_cnt {
                        rgb.push(f16::from_bits(f16_slice[i * 4]).to_f32());
                        rgb.push(f16::from_bits(f16_slice[i * 4 + 1]).to_f32());
                        rgb.push(f16::from_bits(f16_slice[i * 4 + 2]).to_f32());
                    }
                    let bc6h = compress_rgb_f32_to_bc6h_ufloat(entry.pixel_w, entry.pixel_h, &rgb);
                    let bw = entry.pixel_w.div_ceil(4);
                    let bh = entry.pixel_h.div_ceil(4);
                    (std::borrow::Cow::Owned(bc6h), bw * 16, bh)
                }
                _ => (
                    std::borrow::Cow::Borrowed(raw_bytes),
                    entry.pixel_w * 4,
                    entry.pixel_h,
                ),
            };

        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.chunks[loc.chunk_idx].tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x: ox, y: oy, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &upload_buf,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(rows_per_image),
            },
            wgpu::Extent3d {
                width: entry.pixel_w,
                height: entry.pixel_h,
                depth_or_array_layers: 1,
            },
        );

        let slot_idx = usize::from(loc.tile_y) * self.chunks[loc.chunk_idx].cols as usize
            + usize::from(loc.tile_x);
        self.chunks[loc.chunk_idx].slots[slot_idx] = Some(key);
        self.resident_pages.insert(
            key,
            ResidentPageMeta {
                chunk_idx: loc.chunk_idx,
                tile_x: loc.tile_x,
                tile_y: loc.tile_y,
                last_used_frame: self.current_frame,
            },
        );

        let packed_pt = pack_page_table_entry(loc.chunk_idx, loc.tile_x, loc.tile_y, key.mip);
        Self::write_page_table_entry(
            queue,
            &self.page_table_tex,
            self.page_table_mips,
            key.udim_layer,
            key.mip,
            key.page_x,
            key.page_y,
            packed_pt,
        );
        self.stats.uploads_total += 1;
        self.refresh_stats_vram();
    }

    fn process_feedback_keys(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        raw_keys: &[u32],
    ) {
        self.current_frame += 1;
        let mut requested: Vec<VTexPageKey> = Vec::new();
        for &raw in raw_keys {
            let Some((udim_layer, mip, page_x, page_y)) = decode_feedback_key(raw) else {
                continue;
            };
            let Some(&(vtex_id, _)) = self.layer_owner.get(usize::from(udim_layer)) else {
                continue;
            };
            let key = VTexPageKey {
                vtex_id,
                udim_layer,
                mip,
                page_x,
                page_y,
            };
            if let Some(meta) = self.resident_pages.get_mut(&key) {
                meta.last_used_frame = self.current_frame;
                self.stats.cache_hits += 1;
            } else if !requested.contains(&key) {
                self.stats.cache_misses += 1;
                requested.push(key);
            }
        }
        self.stats.last_frame_feedback_count = raw_keys.len() as u32;

        let mut uploads_this_frame = 0u32;
        for key in requested {
            if uploads_this_frame >= self.config.max_uploads_per_frame {
                break;
            }
            let Some(&(_, udim)) = self.layer_owner.get(usize::from(key.udim_layer)) else {
                continue;
            };
            let tex_idx = key.vtex_id as usize;
            let Some((cook_fmt, entry, page_bytes)) = self.textures.get(tex_idx).and_then(|reg| {
                let &p_idx = reg.page_index.get(&(udim, key.mip, key.page_x, key.page_y))?;
                let entry = reg.cooked.desc.pages[p_idx];
                let bytes = reg.cooked.page_bytes(&entry)?.to_vec();
                Some((reg.cooked.desc.format, entry, bytes))
            }) else {
                continue;
            };
            let Some(loc) = self.acquire_physical_slot(device, queue, cook_fmt) else {
                continue;
            };
            self.upload_page_into_slot(queue, key, entry, &page_bytes, cook_fmt, &loc);
            uploads_this_frame += 1;
        }
        self.stats.last_frame_uploads = uploads_this_frame;
    }

    fn ensure_probe_target(
        &mut self,
        device: &wgpu::Device,
        w: u32,
        h: u32,
        format: wgpu::TextureFormat,
    ) -> &wgpu::TextureView {
        let needs = match &self.probe_tex {
            Some((_, _, pw, ph, pf)) => *pw != w || *ph != h || *pf != format,
            None => true,
        };
        if needs {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("aether-vtex-probe"),
                size: wgpu::Extent3d {
                    width: w.max(1),
                    height: h.max(1),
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
            self.probe_tex = Some((tex, view, w.max(1), h.max(1), format));
        }
        &self.probe_tex.as_ref().expect("probe_tex").1
    }

    /// Render UDIM-mapped geometry into a target (or internal probe) while emitting GPU feedback,
    /// and optionally synchronously read back feedback and stream LRU pages into the physical atlas.
    #[allow(clippy::too_many_arguments)]
    pub fn render_udim_pass(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        handle: VTexHandle,
        view_proj: Mat4,
        vertices: &[VTexVertex],
        indices: &[u32],
        target_view_and_format: Option<(&wgpu::TextureView, wgpu::TextureFormat)>,
        probe_extent: (u32, u32),
        flush_streaming: bool,
    ) -> Result<VTexStats, RenderError> {
        let reg = self
            .textures
            .get(handle.0 as usize)
            .ok_or(RenderError::Geometry("Invalid VTexHandle"))?;
        let (tile_w, tile_h, mip_levels, is_hdr) = (
            reg.cooked.desc.tile_width,
            reg.cooked.desc.tile_height,
            reg.cooked.desc.mip_levels,
            reg.cooked.desc.format.is_hdr(),
        );
        let default_fmt = if is_hdr {
            wgpu::TextureFormat::Rgba16Float
        } else {
            wgpu::TextureFormat::Rgba8UnormSrgb
        };
        let target_fmt = target_view_and_format.map_or(default_fmt, |(_, f)| f);

        let u_data = VTexPassUniformsGpu {
            view_proj: view_proj.to_cols_array_2d(),
            params0: [handle.0, self.config.page_size, self.config.border_px, mip_levels],
            params1: [
                tile_w,
                tile_h,
                self.page_table_mips,
                tile_h.div_ceil(self.config.page_size),
            ],
        };
        queue.write_buffer(&self.pass_uniform_buf, 0, bytes_of(&u_data));
        queue.write_buffer(&self.feedback_buf, 0, &self.zeros_feedback);

        let mut chunk_metas = [[1u32, 1u32, 1u32, 1u32]; MAX_VTEX_ATLAS_CHUNKS];
        for (i, c) in self.chunks.iter().enumerate().take(MAX_VTEX_ATLAS_CHUNKS) {
            chunk_metas[i] = [c.width_px, c.height_px, c.cols, c.rows];
        }
        queue.write_buffer(&self.chunk_metas_buf, 0, cast_slice(&chunk_metas));

        let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vtex-vb"),
            contents: cast_slice(vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-vtex-ib"),
            contents: cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        let reg = &self.textures[handle.0 as usize];
        let _ = reg.layer_base;
        let _ = &reg.udim_to_layer;
        let bg = if self.hardware_bindless {
            let mut refs: Vec<&wgpu::TextureView> = Vec::with_capacity(MAX_VTEX_ATLAS_CHUNKS);
            for c in self.chunks.iter().take(MAX_VTEX_ATLAS_CHUNKS) {
                refs.push(&c.view);
            }
            while refs.len() < MAX_VTEX_ATLAS_CHUNKS {
                refs.push(&self.dummy_view);
            }
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-vtex-bg"),
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.pass_uniform_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.page_table_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 3, resource: self.chunk_metas_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: reg.udim_lut_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: self.feedback_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureViewArray(&refs) },
                ],
            })
        } else {
            let v0 = self.chunks.first().map_or(&self.dummy_view, |c| &c.view);
            let v1 = self.chunks.get(1).map_or(&self.dummy_view, |c| &c.view);
            let v2 = self.chunks.get(2).map_or(&self.dummy_view, |c| &c.view);
            let v3 = self.chunks.get(3).map_or(&self.dummy_view, |c| &c.view);
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-vtex-bg-fb"),
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.pass_uniform_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&self.page_table_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 3, resource: self.chunk_metas_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 4, resource: reg.udim_lut_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 5, resource: self.feedback_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(v0) },
                    wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(v1) },
                    wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(v2) },
                    wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(v3) },
                ],
            })
        };

        if target_view_and_format.is_none() {
            let _ = self.ensure_probe_target(device, probe_extent.0, probe_extent.1, target_fmt);
        }
        let target_view = match target_view_and_format {
            Some((v, _)) => v,
            None => &self.probe_tex.as_ref().expect("probe_tex").1,
        };

        let pipe = self.pipelines.entry(target_fmt).or_insert_with(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("aether-vtex-pipe"),
                layout: Some(&self.pl),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs_vtex"),
                    buffers: &[Some(crate::pbr::vertex_layout())],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some("fs_vtex"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target_fmt,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    front_face: wgpu::FrontFace::Ccw,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        });

        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-vtex-enc"),
        });
        {
            let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-vtex-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            rpass.set_pipeline(pipe);
            rpass.set_bind_group(0, &bg, &[]);
            rpass.set_vertex_buffer(0, vb.slice(..));
            rpass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            rpass.draw_indexed(0..indices.len() as u32, 0, 0..1);
        }
        if flush_streaming {
            enc.copy_buffer_to_buffer(&self.feedback_buf, 0, &self.feedback_readback_buf, 0, VTEX_FEEDBACK_BYTES);
        }
        queue.submit(Some(enc.finish()));

        if flush_streaming {
            let raw_keys = {
                let slice = self.feedback_readback_buf.slice(..);
                let (tx, rx) = std::sync::mpsc::channel();
                slice.map_async(wgpu::MapMode::Read, move |r| {
                    let _ = tx.send(r);
                });
                let _ = device.poll(wgpu::PollType::wait_indefinitely());
                rx.recv()
                    .map_err(|e| RenderError::MapAsync(e.to_string()))?
                    .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
                let data = slice
                    .get_mapped_range()
                    .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
                let keys: Vec<u32> = cast_slice::<u8, u32>(&data)
                    .iter()
                    .copied()
                    .filter(|&k| k != 0)
                    .collect();
                drop(data);
                self.feedback_readback_buf.unmap();
                keys
            };
            self.process_feedback_keys(device, queue, &raw_keys);
            assert!(
                self.stats.resident_vram_bytes <= self.config.max_vram_bytes,
                "VTex VRAM invariant violated: {} > {}",
                self.stats.resident_vram_bytes,
                self.config.max_vram_bytes
            );
        } else {
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }

        Ok(self.stats)
    }

    /// Read back the internal probe target as RGBA8 (for Rgba8UnormSrgb probe targets).
    pub fn readback_probe_rgba8(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Vec<u8>, RenderError> {
        let Some((tex, _, w, h, fmt)) = &self.probe_tex else {
            return Err(RenderError::Geometry("No VTex probe texture rendered yet"));
        };
        if *fmt == wgpu::TextureFormat::Rgba16Float {
            return Err(RenderError::Geometry("Probe target is Rgba16Float; use readback_probe_rgba16f"));
        }
        let bytes_per_row = (*w * 4).div_ceil(256) * 256;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vtex-probe-rb8"),
            size: u64::from(bytes_per_row) * u64::from(*h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(*h),
                },
            },
            wgpu::Extent3d {
                width: *w,
                height: *h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?
            .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
        let mut out = Vec::with_capacity((*w * *h * 4) as usize);
        for row in 0..*h as usize {
            let s = row * bytes_per_row as usize;
            out.extend_from_slice(&mapped[s..s + (*w * 4) as usize]);
        }
        drop(mapped);
        buf.unmap();
        Ok(out)
    }

    /// Read back the internal probe target as linear `f32` RGBA (for Rgba16Float HDR probe targets).
    pub fn readback_probe_rgba16f(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Vec<f32>, RenderError> {
        let Some((tex, _, w, h, fmt)) = &self.probe_tex else {
            return Err(RenderError::Geometry("No VTex probe texture rendered yet"));
        };
        if *fmt != wgpu::TextureFormat::Rgba16Float {
            return Err(RenderError::Geometry("Probe target is not Rgba16Float"));
        }
        let bytes_per_row = (*w * 8).div_ceil(256) * 256;
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-vtex-probe-rb16f"),
            size: u64::from(bytes_per_row) * u64::from(*h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(*h),
                },
            },
            wgpu::Extent3d {
                width: *w,
                height: *h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?
            .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| RenderError::MapAsync(format!("{e:?}")))?;
        let mut out = Vec::with_capacity((*w * *h * 4) as usize);
        for row in 0..*h as usize {
            let s = row * bytes_per_row as usize;
            let row_u16: &[u16] = cast_slice(&mapped[s..s + (*w * 8) as usize]);
            for &bits in row_u16 {
                out.push(f16::from_bits(bits).to_f32());
            }
        }
        drop(mapped);
        buf.unmap();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_cook::{cook_udim_tiles_hdr_f32, cook_udim_tiles_rgba8, VTexTileConfig};

    fn make_solid_udim_quad(x0: f32, x1: f32, udim_idx: u32) -> (Vec<VTexVertex>, Vec<u32>) {
        let u0 = udim_idx as f32 + 0.1;
        let u1 = udim_idx as f32 + 0.9;
        let v0 = 0.1;
        let v1 = 0.9;
        let verts = vec![
            VTexVertex {
                position: [x0, -1.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                uv: [u0, v1],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            VTexVertex {
                position: [x1, -1.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                uv: [u1, v1],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            VTexVertex {
                position: [x1, 1.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                uv: [u1, v0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            VTexVertex {
                position: [x0, 1.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                uv: [u0, v0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
        ];
        let indices = vec![0, 1, 2, 0, 2, 3];
        (verts, indices)
    }

    fn combine_quads(a: (Vec<VTexVertex>, Vec<u32>), b: (Vec<VTexVertex>, Vec<u32>)) -> (Vec<VTexVertex>, Vec<u32>) {
        let base = a.0.len() as u32;
        let mut verts = a.0;
        verts.extend(b.0);
        let mut idx = a.1;
        idx.extend(b.1.into_iter().map(|i| i + base));
        (verts, idx)
    }

    fn run_vtex_udim_lru_and_hdr(backends: wgpu::Backends, label: &str) {
        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(backends));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let req_features = adapter.features()
            & (wgpu::Features::TEXTURE_BINDING_ARRAY
                | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING
                | wgpu::Features::TEXTURE_COMPRESSION_BC);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("vtex-lru-test"),
            required_features: req_features,
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        }))
        .expect("device");
        assert!(
            device.features().contains(wgpu::Features::TEXTURE_BINDING_ARRAY),
            "{label}: RTX 5060 Ti must support TEXTURE_BINDING_ARRAY"
        );
        assert!(
            device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
            "{label}: RTX 5060 Ti must support TEXTURE_COMPRESSION_BC"
        );

        // 80 KiB tight budget: 32 KiB feedback + 32 B page table -> fits ONE 2x1 chunk (2 physical slots).
        let cfg = VTexBudgetConfig {
            max_vram_bytes: 80 * 1024,
            page_size: 128,
            border_px: 4,
            max_mip_levels: 2,
            max_uploads_per_frame: 8,
            prefer_bc: true,
        };
        let mut vtex = VTexGpu::new(&device, &queue, cfg).expect("vtex");

        // Cook 4 distinct 128x128 UDIM tiles: 1001=Red, 1002=Green, 1003=Blue, 1004=Yellow.
        let mk_tile = |rgba: [u8; 4]| -> Vec<u8> { rgba.repeat(128 * 128) };
        let t1 = mk_tile([240, 20, 20, 255]);
        let t2 = mk_tile([20, 235, 25, 255]);
        let t3 = mk_tile([25, 30, 245, 255]);
        let t4 = mk_tile([240, 225, 20, 255]);
        let cooked = cook_udim_tiles_rgba8(
            "udim_4tile_bc7",
            &[
                (1001, 128, 128, &t1),
                (1002, 128, 128, &t2),
                (1003, 128, 128, &t3),
                (1004, 128, 128, &t4),
            ],
            VTexCookFormat::Bc7RgbaUnormSrgb,
            VTexTileConfig {
                page_size: 128,
                border_px: 4,
            },
            2,
        )
        .expect("cook 4 UDIMs");

        let handle = vtex
            .register_udim_virtual_texture(&device, &queue, cooked)
            .expect("register UDIM");
        assert!(
            vtex.tracked_vram_bytes() <= cfg.max_vram_bytes,
            "{label}: initial VRAM exceeds budget"
        );

        let vp = Mat4::IDENTITY;
        let (v12, i12) = combine_quads(
            make_solid_udim_quad(-1.0, 0.0, 0),
            make_solid_udim_quad(0.0, 1.0, 1),
        );
        let (v34, i34) = combine_quads(
            make_solid_udim_quad(-1.0, 0.0, 2),
            make_solid_udim_quad(0.0, 1.0, 3),
        );

        // Frame 1: cold miss on 1001 + 1002 triggers GPU feedback -> uploads 2 pages into 2 slots.
        let s1 = vtex
            .render_udim_pass(&device, &queue, handle, vp, &v12, &i12, None, (128, 128), true)
            .expect("frame 1");
        assert!(s1.resident_vram_bytes <= cfg.max_vram_bytes);
        assert_eq!(s1.max_physical_slots, 2, "{label}: expected 2 physical slots under 80 KiB budget: {s1:?}");
        assert_eq!(s1.resident_pages, 2, "{label}: 1001 & 1002 streamed in: {s1:?}");

        // Frame 2: re-render 1001 + 1002 -> resident hit -> readback probe confirms Red & Green.
        let s2 = vtex
            .render_udim_pass(&device, &queue, handle, vp, &v12, &i12, None, (128, 128), true)
            .expect("frame 2");
        assert!(s2.resident_vram_bytes <= cfg.max_vram_bytes);
        assert!(s2.cache_hits > s1.cache_hits);
        let px12 = vtex.readback_probe_rgba8(&device, &queue).expect("probe 12");
        let left = (64 * 128 + 32) * 4;
        let right = (64 * 128 + 96) * 4;
        assert!(
            px12[left] > 170 && px12[left + 1] < 60 && px12[left + 2] < 60,
            "{label}: UDIM 1001 must sample Red, got {:?}",
            &px12[left..left + 4]
        );
        assert!(
            px12[right + 1] > 170 && px12[right] < 60 && px12[right + 2] < 60,
            "{label}: UDIM 1002 must sample Green, got {:?}",
            &px12[right..right + 4]
        );

        // Frame 3: switch camera/geometry to UDIM 1003 + 1004 -> evicts cold 1001 & 1002 via LRU!
        let s3 = vtex
            .render_udim_pass(&device, &queue, handle, vp, &v34, &i34, None, (128, 128), true)
            .expect("frame 3");
        assert!(s3.resident_vram_bytes <= cfg.max_vram_bytes);
        assert!(
            s3.evictions >= 2,
            "{label}: switching to 1003+1004 under 2-slot cap must evict cold 1001+1002: {s3:?}"
        );
        assert_eq!(s3.resident_pages, 2);

        // Frame 4: re-render 1003 + 1004 -> resident hit -> probe confirms Blue & Yellow.
        let s4 = vtex
            .render_udim_pass(&device, &queue, handle, vp, &v34, &i34, None, (128, 128), true)
            .expect("frame 4");
        assert!(s4.resident_vram_bytes <= cfg.max_vram_bytes);
        let px34 = vtex.readback_probe_rgba8(&device, &queue).expect("probe 34");
        assert!(
            px34[left + 2] > 170 && px34[left] < 60 && px34[left + 1] < 60,
            "{label}: UDIM 1003 must sample Blue, got {:?}",
            &px34[left..left + 4]
        );
        assert!(
            px34[right] > 170 && px34[right + 1] > 160 && px34[right + 2] < 60,
            "{label}: UDIM 1004 must sample Yellow, got {:?}",
            &px34[right..right + 4]
        );

        // Part B: HDR BC6H UDIM streaming preserving > 100.0 radiance values.
        let mut hdr_cfg = cfg;
        hdr_cfg.max_vram_bytes = 256 * 1024;
        let mut hdr_vtex = VTexGpu::new(&device, &queue, hdr_cfg).expect("hdr vtex");
        let hdr_tile: Vec<f32> = [160.0f32, 95.0, 25.0].repeat(128 * 128);
        let hdr_cooked = cook_udim_tiles_hdr_f32(
            "udim_hdr_bc6h",
            &[(1001, 128, 128, &hdr_tile)],
            VTexCookFormat::Bc6hRgbUfloat,
            VTexTileConfig {
                page_size: 128,
                border_px: 4,
            },
            1,
        )
        .expect("cook hdr UDIM");
        let hdr_h = hdr_vtex
            .register_udim_virtual_texture(&device, &queue, hdr_cooked)
            .expect("register hdr");
        let (vh, ih) = make_solid_udim_quad(-1.0, 1.0, 0);
        let sh1 = hdr_vtex
            .render_udim_pass(&device, &queue, hdr_h, vp, &vh, &ih, None, (64, 64), true)
            .expect("hdr frame 1");
        assert!(sh1.resident_vram_bytes <= hdr_cfg.max_vram_bytes);
        let _ = hdr_vtex
            .render_udim_pass(&device, &queue, hdr_h, vp, &vh, &ih, None, (64, 64), true)
            .expect("hdr frame 2");
        let f16_px = hdr_vtex.readback_probe_rgba16f(&device, &queue).expect("hdr probe");
        let c = (32 * 64 + 32) * 4;
        assert!(
            f16_px[c] > 110.0,
            "{label}: BC6H UDIM must stream HDR > 110.0, got {:?}",
            &f16_px[c..c + 4]
        );
    }

    #[test]
    fn gpu_m2_2_vtex_udim_lru_budget_dx12_and_vulkan() {
        run_vtex_udim_lru_and_hdr(wgpu::Backends::DX12, "DX12");
        run_vtex_udim_lru_and_hdr(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_vtex_cross_format_chunk_eviction(backends: wgpu::Backends, label: &str) {
        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(backends));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let req_features = adapter.features()
            & (wgpu::Features::TEXTURE_BINDING_ARRAY
                | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING
                | wgpu::Features::TEXTURE_COMPRESSION_BC);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("vtex-cross-format-eviction-test"),
            required_features: req_features,
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        }))
        .expect("device");
        assert!(
            device.features().contains(wgpu::Features::TEXTURE_BINDING_ARRAY)
                && device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
            "{label}: RTX 5060 Ti must support bindless + BC compression"
        );

        // Verify array-layer limit validation returns Err cleanly instead of panicking on Limits::default().
        {
            let lim_cfg = VTexBudgetConfig {
                max_vram_bytes: 16 * 1024 * 1024,
                page_size: 16,
                border_px: 4,
                max_mip_levels: 5,
                max_uploads_per_frame: 8,
                prefer_bc: true,
            };
            let mut lim_vtex = VTexGpu::new(&device, &queue, lim_cfg).expect("lim vtex");
            let tile16 = [200u8, 100, 50, 255].repeat(16 * 16);
            let mut many_tiles = Vec::new();
            for v in 0..7u16 {
                for u in 0..10u16 {
                    let udim = 1001 + v * 10 + u;
                    many_tiles.push((udim, 16u32, 16u32, tile16.as_slice()));
                }
            }
            let cooked_many = cook_udim_tiles_rgba8(
                "too_many_layers",
                &many_tiles,
                VTexCookFormat::Bc7RgbaUnormSrgb,
                VTexTileConfig {
                    page_size: 16,
                    border_px: 4,
                },
                5,
            )
            .expect("cook 70 UDIMs");
            let err = lim_vtex
                .register_udim_virtual_texture(&device, &queue, cooked_many)
                .expect_err("70 * 5 = 350 > default max_texture_array_layers (256) must return Err");
            assert!(matches!(err, RenderError::Geometry(_)), "{label}: unexpected err {err:?}");
        }

        // Tight 40,000 B budget with 16x16 page + 4px border (padded=24x24):
        // Feedback = 32,768 B; page table = 12 B; remaining ~7,220 B fits:
        //   Chunk 0: Bc7RgbaUnormSrgb (2x2 = 2,304 B)
        //   Chunk 1: Rgba16Float (1x1 = 4,608 B)
        // Loading Bc7RgbaUnorm forces Chunk 0 eviction -> Chunk 1 shifts from idx 1 -> idx 0.
        let cfg = VTexBudgetConfig {
            max_vram_bytes: 40_000,
            page_size: 16,
            border_px: 4,
            max_mip_levels: 1,
            max_uploads_per_frame: 8,
            prefer_bc: true,
        };
        let mut vtex = VTexGpu::new(&device, &queue, cfg).expect("vtex");

        let red_rgba = [240u8, 20, 20, 255].repeat(16 * 16);
        let blue_rgba = [15u8, 25, 245, 255].repeat(16 * 16);
        let green_hdr = [0.1f32, 40.0, 0.1].repeat(16 * 16);

        let c_red = cook_udim_tiles_rgba8(
            "cf_red_bc7_srgb",
            &[(1001, 16, 16, &red_rgba)],
            VTexCookFormat::Bc7RgbaUnormSrgb,
            VTexTileConfig {
                page_size: 16,
                border_px: 4,
            },
            1,
        )
        .expect("cook red");
        let c_green = cook_udim_tiles_hdr_f32(
            "cf_green_rgba16f",
            &[(1001, 16, 16, &green_hdr)],
            VTexCookFormat::Rgba16Float,
            VTexTileConfig {
                page_size: 16,
                border_px: 4,
            },
            1,
        )
        .expect("cook green");
        let c_blue = cook_udim_tiles_rgba8(
            "cf_blue_bc7_unorm",
            &[(1001, 16, 16, &blue_rgba)],
            VTexCookFormat::Bc7RgbaUnorm,
            VTexTileConfig {
                page_size: 16,
                border_px: 4,
            },
            1,
        )
        .expect("cook blue");

        let h_red = vtex
            .register_udim_virtual_texture(&device, &queue, c_red)
            .expect("reg red");
        let h_green = vtex
            .register_udim_virtual_texture(&device, &queue, c_green)
            .expect("reg green");
        let h_blue = vtex
            .register_udim_virtual_texture(&device, &queue, c_blue)
            .expect("reg blue");

        let vp = Mat4::IDENTITY;
        let (verts, idx) = make_solid_udim_quad(-1.0, 1.0, 0);

        // 1. Stream Red (Chunk 0) and confirm hit
        let s1 = vtex
            .render_udim_pass(&device, &queue, h_red, vp, &verts, &idx, None, (64, 64), true)
            .expect("red 1");
        assert!(s1.resident_vram_bytes <= cfg.max_vram_bytes);
        let s2 = vtex
            .render_udim_pass(&device, &queue, h_red, vp, &verts, &idx, None, (64, 64), true)
            .expect("red 2");
        assert!(s2.resident_vram_bytes <= cfg.max_vram_bytes);
        let p_red = vtex.readback_probe_rgba8(&device, &queue).expect("probe red");
        let c = (32 * 64 + 32) * 4;
        assert!(p_red[c] > 180 && p_red[c + 1] < 60, "{label}: expected red, got {:?}", &p_red[c..c + 4]);

        // 2. Stream HDR Green (Chunk 1) and confirm hit
        let s3 = vtex
            .render_udim_pass(&device, &queue, h_green, vp, &verts, &idx, None, (64, 64), true)
            .expect("green 1");
        assert!(s3.resident_vram_bytes <= cfg.max_vram_bytes);
        let s4 = vtex
            .render_udim_pass(&device, &queue, h_green, vp, &verts, &idx, None, (64, 64), true)
            .expect("green 2");
        assert!(s4.resident_vram_bytes <= cfg.max_vram_bytes);
        let p_green = vtex.readback_probe_rgba16f(&device, &queue).expect("probe green");
        assert!(
            p_green[c + 1] > 30.0 && p_green[c] < 1.0 && p_green[c + 2] < 1.0,
            "{label}: expected HDR green, got {:?}",
            &p_green[c..c + 4]
        );

        // 3. Stream Blue (Bc7RgbaUnorm): forces cross-format eviction of Chunk 0 (Red),
        //    shifting Chunk 1 (HDR Green) -> Chunk 0 and syncing GPU page_table_tex!
        let s5 = vtex
            .render_udim_pass(&device, &queue, h_blue, vp, &verts, &idx, None, (64, 64), true)
            .expect("blue 1");
        assert!(s5.resident_vram_bytes <= cfg.max_vram_bytes);
        assert!(s5.evictions >= 1, "{label}: expected cross-format chunk eviction: {s5:?}");
        let s6 = vtex
            .render_udim_pass(&device, &queue, h_blue, vp, &verts, &idx, None, (64, 64), true)
            .expect("blue 2");
        assert!(s6.resident_vram_bytes <= cfg.max_vram_bytes);
        let p_blue = vtex.readback_probe_rgba8(&device, &queue).expect("probe blue");
        assert!(
            p_blue[c + 2] > 200 && p_blue[c] < 100 && p_blue[c + 1] < 110,
            "{label}: expected blue (linear Bc7RgbaUnorm encoded to sRGB), got {:?}",
            &p_blue[c..c + 4]
        );

        // 4. Re-render HDR Green WITHOUT streaming (pure cached hit on shifted Chunk 0)!
        let s7 = vtex
            .render_udim_pass(&device, &queue, h_green, vp, &verts, &idx, None, (64, 64), false)
            .expect("green cached hit");
        assert!(s7.resident_vram_bytes <= cfg.max_vram_bytes);
        let p_green_after = vtex
            .readback_probe_rgba16f(&device, &queue)
            .expect("probe green after shift");
        assert!(
            p_green_after[c + 1] > 30.0 && p_green_after[c] < 1.0 && p_green_after[c + 2] < 1.0,
            "{label}: cached hit on shifted Rgba16Float chunk must sample HDR green [0.1, 40.0, 0.1], got {:?}",
            &p_green_after[c..c + 4]
        );
    }

    #[test]
    fn gpu_m2_2_vtex_cross_format_chunk_eviction_dx12_and_vulkan() {
        run_vtex_cross_format_chunk_eviction(wgpu::Backends::DX12, "DX12");
        run_vtex_cross_format_chunk_eviction(wgpu::Backends::VULKAN, "Vulkan");
    }
}
