//! Pure-Rust BC1/BC4/BC7 GPU Texture Compression, `.apak` Streaming Asset Bundles,
//! and Persistent On-Disk `wgpu::PipelineCache` (PSO Disk Cache).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Magic bytes for Aether `.apak` binary asset bundles.
pub const APAK_MAGIC: &[u8; 4] = b"APAK";
/// Current `.apak` binary format version.
pub const APAK_VERSION: u32 = 1;

// ---- FNV-1a 64-bit Checksum ----

pub fn fnv1a_64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

// ---- Block Extraction Helper ----

fn sample_block_rgba(w: u32, h: u32, rgba: &[u8], bx: u32, by: u32) -> [[u8; 4]; 16] {
    let mut block = [[0u8; 4]; 16];
    let w_max = w.saturating_sub(1);
    let h_max = h.saturating_sub(1);
    for py in 0..4u32 {
        let y = (by * 4 + py).min(h_max);
        for px in 0..4u32 {
            let x = (bx * 4 + px).min(w_max);
            let idx = ((y * w + x) as usize) * 4;
            if idx + 3 < rgba.len() {
                block[(py * 4 + px) as usize] = [
                    rgba[idx],
                    rgba[idx + 1],
                    rgba[idx + 2],
                    rgba[idx + 3],
                ];
            }
        }
    }
    block
}

// ---- BC1 (DXT1) 8-byte/block Encoder (8x VRAM reduction vs RGBA8) ----

fn rgb888_to_565(r: u8, g: u8, b: u8) -> u16 {
    let r5 = (u16::from(r) >> 3) & 0x1F;
    let g6 = (u16::from(g) >> 2) & 0x3F;
    let b5 = (u16::from(b) >> 3) & 0x1F;
    (r5 << 11) | (g6 << 5) | b5
}

fn rgb565_to_888(c: u16) -> [i32; 3] {
    let r5 = ((c >> 11) & 0x1F) as i32;
    let g6 = ((c >> 5) & 0x3F) as i32;
    let b5 = (c & 0x1F) as i32;
    [
        (r5 << 3) | (r5 >> 2),
        (g6 << 2) | (g6 >> 4),
        (b5 << 3) | (b5 >> 2),
    ]
}

/// Compress an `RGBA8` image (`w * h * 4` bytes) into BC1 (8 bytes per 4x4 block).
pub fn compress_rgba_to_bc1(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let bw = w.max(1).div_ceil(4);
    let bh = h.max(1).div_ceil(4);
    let mut out = Vec::with_capacity((bw * bh * 8) as usize);

    for by in 0..bh {
        for bx in 0..bw {
            let block = sample_block_rgba(w, h, rgba, bx, by);
            let mut min_c = [255u8; 3];
            let mut max_c = [0u8; 3];
            for p in &block {
                for ch in 0..3 {
                    min_c[ch] = min_c[ch].min(p[ch]);
                    max_c[ch] = max_c[ch].max(p[ch]);
                }
            }
            let mut c0 = rgb888_to_565(max_c[0], max_c[1], max_c[2]);
            let mut c1 = rgb888_to_565(min_c[0], min_c[1], min_c[2]);
            if c0 < c1 {
                std::mem::swap(&mut c0, &mut c1);
            }
            let e0 = rgb565_to_888(c0);
            let e1 = rgb565_to_888(c1);
            let palette = if c0 > c1 {
                [
                    e0,
                    e1,
                    [
                        (2 * e0[0] + e1[0] + 1) / 3,
                        (2 * e0[1] + e1[1] + 1) / 3,
                        (2 * e0[2] + e1[2] + 1) / 3,
                    ],
                    [
                        (e0[0] + 2 * e1[0] + 1) / 3,
                        (e0[1] + 2 * e1[1] + 1) / 3,
                        (e0[2] + 2 * e1[2] + 1) / 3,
                    ],
                ]
            } else {
                [e0, e1, e0, e1]
            };

            let mut indices = 0u32;
            for (i, p) in block.iter().enumerate() {
                let mut best_idx = 0u32;
                let mut best_err = i32::MAX;
                for (k, pal) in palette.iter().enumerate() {
                    let dr = i32::from(p[0]) - pal[0];
                    let dg = i32::from(p[1]) - pal[1];
                    let db = i32::from(p[2]) - pal[2];
                    let err = dr * dr + dg * dg + db * db;
                    if err < best_err {
                        best_err = err;
                        best_idx = k as u32;
                    }
                }
                indices |= (best_idx & 3) << (i * 2);
            }
            out.extend_from_slice(&c0.to_le_bytes());
            out.extend_from_slice(&c1.to_le_bytes());
            out.extend_from_slice(&indices.to_le_bytes());
        }
    }
    out
}

// ---- BC4 (Single-Channel Red) 8-byte/block Encoder ----

/// Compress the red channel of an `RGBA8` image (`w * h * 4` bytes) into BC4 (8 bytes per 4x4 block).
pub fn compress_rgba_to_bc4(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let bw = w.max(1).div_ceil(4);
    let bh = h.max(1).div_ceil(4);
    let mut out = Vec::with_capacity((bw * bh * 8) as usize);

    for by in 0..bh {
        for bx in 0..bw {
            let block = sample_block_rgba(w, h, rgba, bx, by);
            let mut r_min = 255u8;
            let mut r_max = 0u8;
            for p in &block {
                r_min = r_min.min(p[0]);
                r_max = r_max.max(p[0]);
            }
            let r0 = r_max;
            let r1 = r_min;
            let mut palette = [0i32; 8];
            palette[0] = i32::from(r0);
            palette[1] = i32::from(r1);
            if r0 > r1 {
                for k in 1..7 {
                    palette[k + 1] = ((7 - k as i32) * i32::from(r0) + (k as i32) * i32::from(r1) + 3) / 7;
                }
            } else {
                for slot in palette.iter_mut().skip(2) {
                    *slot = i32::from(r0);
                }
            }

            let mut bits = 0u64;
            for (i, p) in block.iter().enumerate() {
                let v = i32::from(p[0]);
                let mut best_idx = 0u64;
                let mut best_err = i32::MAX;
                for (k, &pal) in palette.iter().enumerate() {
                    let err = (v - pal).abs();
                    if err < best_err {
                        best_err = err;
                        best_idx = k as u64;
                    }
                }
                bits |= (best_idx & 7) << (i * 3);
            }
            out.push(r0);
            out.push(r1);
            let idx_bytes = bits.to_le_bytes();
            out.extend_from_slice(&idx_bytes[..6]);
        }
    }
    out
}

// ---- BC7 Mode 6 (16-byte/block RGBA, 7-bit + P-bit endpoints, 4-bit indices) ----

const BC7_WEIGHTS4: [i32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

struct BitWriter {
    bits: u128,
    pos: u32,
}

impl BitWriter {
    fn new() -> Self {
        Self { bits: 0, pos: 0 }
    }

    fn write(&mut self, val: u32, count: u32) {
        let mask = (1u128 << count) - 1;
        self.bits |= (u128::from(val) & mask) << self.pos;
        self.pos += count;
    }

    fn to_bytes(&self) -> [u8; 16] {
        self.bits.to_le_bytes()
    }
}

struct BitReader {
    bits: u128,
    pos: u32,
}

impl BitReader {
    fn from_bytes(bytes: &[u8; 16]) -> Self {
        Self {
            bits: u128::from_le_bytes(*bytes),
            pos: 0,
        }
    }

    fn read(&mut self, count: u32) -> u32 {
        let mask = (1u128 << count) - 1;
        let v = ((self.bits >> self.pos) & mask) as u32;
        self.pos += count;
        v
    }
}

#[inline]
fn bc7_interp4(e0: i32, e1: i32, idx: usize) -> i32 {
    let w = BC7_WEIGHTS4[idx];
    ((64 - w) * e0 + w * e1 + 32) >> 6
}

fn encode_bc7_mode6_block(block: &[[u8; 4]; 16]) -> [u8; 16] {
    // Compute bounding box and principal diagonal in RGBA space.
    let mut min_v = [255.0f32; 4];
    let mut max_v = [0.0f32; 4];
    for p in block {
        for c in 0..4 {
            let f = f32::from(p[c]);
            min_v[c] = min_v[c].min(f);
            max_v[c] = max_v[c].max(f);
        }
    }

    // Refine endpoints along the diagonal using extreme projections.
    let mut axis = [0.0f32; 4];
    let mut axis_len2 = 0.0f32;
    for c in 0..4 {
        axis[c] = max_v[c] - min_v[c];
        axis_len2 += axis[c] * axis[c];
    }

    let mut e0_f = min_v;
    let mut e1_f = max_v;
    if axis_len2 > 1.0 {
        let mut lo_proj = f32::INFINITY;
        let mut hi_proj = f32::NEG_INFINITY;
        let mut lo_i = 0usize;
        let mut hi_i = 0usize;
        for (i, p) in block.iter().enumerate() {
            let proj = (f32::from(p[0]) - min_v[0]) * axis[0]
                + (f32::from(p[1]) - min_v[1]) * axis[1]
                + (f32::from(p[2]) - min_v[2]) * axis[2]
                + (f32::from(p[3]) - min_v[3]) * axis[3];
            if proj < lo_proj {
                lo_proj = proj;
                lo_i = i;
            }
            if proj > hi_proj {
                hi_proj = proj;
                hi_i = i;
            }
        }
        for c in 0..4 {
            e0_f[c] = f32::from(block[lo_i][c]);
            e1_f[c] = f32::from(block[hi_i][c]);
        }
    }

    // 2 iterations of least-squares endpoint refinement in RGBA space.
    for _ in 0..2 {
        let dir = [
            e1_f[0] - e0_f[0],
            e1_f[1] - e0_f[1],
            e1_f[2] - e0_f[2],
            e1_f[3] - e0_f[3],
        ];
        let denom = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2] + dir[3] * dir[3];
        if denom < 1e-4 {
            break;
        }
        let inv_denom = 1.0 / denom;
        let mut a00 = 0.0f32;
        let mut a01 = 0.0f32;
        let mut a11 = 0.0f32;
        let mut b0 = [0.0f32; 4];
        let mut b1 = [0.0f32; 4];
        for p in block {
            let proj = ((f32::from(p[0]) - e0_f[0]) * dir[0]
                + (f32::from(p[1]) - e0_f[1]) * dir[1]
                + (f32::from(p[2]) - e0_f[2]) * dir[2]
                + (f32::from(p[3]) - e0_f[3]) * dir[3])
                * inv_denom;
            let t = proj.clamp(0.0, 1.0);
            let idx = ((t * 15.0 + 0.5) as usize).min(15);
            let w1 = BC7_WEIGHTS4[idx] as f32 * (1.0 / 64.0);
            let w0 = 1.0 - w1;
            a00 += w0 * w0;
            a01 += w0 * w1;
            a11 += w1 * w1;
            for c in 0..4 {
                let v = f32::from(p[c]);
                b0[c] += w0 * v;
                b1[c] += w1 * v;
            }
        }
        let det = a00 * a11 - a01 * a01;
        if det.abs() > 1e-4 {
            let inv_det = 1.0 / det;
            for c in 0..4 {
                e0_f[c] = ((a11 * b0[c] - a01 * b1[c]) * inv_det).clamp(0.0, 255.0);
                e1_f[c] = ((a00 * b1[c] - a01 * b0[c]) * inv_det).clamp(0.0, 255.0);
            }
        }
    }

    // Choose best P-bit parity (p0, p1) in {0, 1}^2 by evaluating quantized 7-bit + P-bit endpoints.
    let quant_ep = |ef: &[f32; 4], pbit: u32| -> ([u32; 4], [i32; 4]) {
        let mut ep7 = [0u32; 4];
        let mut full8 = [0i32; 4];
        for c in 0..4 {
            let v = ef[c].round().clamp(0.0, 255.0) as u32;
            // Nearest 7-bit prefix whose LSB matches pbit
            let best7 = ((v.saturating_sub(pbit) + 1) >> 1).min(127);
            ep7[c] = best7;
            full8[c] = ((best7 << 1) | pbit) as i32;
        }
        (ep7, full8)
    };

    let mut best_err = i64::MAX;
    let mut best_ep0 = [0u32; 4];
    let mut best_ep1 = [0u32; 4];
    let mut best_p0 = 0u32;
    let mut best_p1 = 0u32;
    let mut best_idxs = [0usize; 16];

    for p0 in 0..=1u32 {
        let (ep0_7, f0) = quant_ep(&e0_f, p0);
        for p1 in 0..=1u32 {
            let (ep1_7, f1) = quant_ep(&e1_f, p1);
            let mut palette = [[0i32; 4]; 16];
            for (k, slot) in palette.iter_mut().enumerate() {
                for c in 0..4 {
                    slot[c] = bc7_interp4(f0[c], f1[c], k);
                }
            }
            let mut err_sum = 0i64;
            let mut cur_idxs = [0usize; 16];
            for (i, p) in block.iter().enumerate() {
                let mut b_idx = 0usize;
                let mut b_err = i32::MAX;
                for (k, pal) in palette.iter().enumerate() {
                    let dr = i32::from(p[0]) - pal[0];
                    let dg = i32::from(p[1]) - pal[1];
                    let db = i32::from(p[2]) - pal[2];
                    let da = i32::from(p[3]) - pal[3];
                    let e = dr * dr + dg * dg + db * db + da * da;
                    if e < b_err {
                        b_err = e;
                        b_idx = k;
                    }
                }
                cur_idxs[i] = b_idx;
                err_sum += i64::from(b_err);
            }
            if err_sum < best_err {
                best_err = err_sum;
                best_ep0 = ep0_7;
                best_ep1 = ep1_7;
                best_p0 = p0;
                best_p1 = p1;
                best_idxs = cur_idxs;
            }
        }
    }

    // Anchor index 0 must have MSB == 0 (i.e. <= 7). Swap endpoints & invert indices if >= 8.
    if best_idxs[0] >= 8 {
        std::mem::swap(&mut best_ep0, &mut best_ep1);
        std::mem::swap(&mut best_p0, &mut best_p1);
        for idx in &mut best_idxs {
            *idx = 15 - *idx;
        }
    }

    let mut bw = BitWriter::new();
    // Mode 6 header: 0b1000000 (7 bits: 6 zeros then 1 one)
    bw.write(0b100_0000, 7);
    // Endpoints: R0, R1, G0, G1, B0, B1, A0, A1 (7 bits each)
    for c in 0..4 {
        bw.write(best_ep0[c], 7);
        bw.write(best_ep1[c], 7);
    }
    // P-bits: P0, P1 (1 bit each)
    bw.write(best_p0, 1);
    bw.write(best_p1, 1);
    // Anchor index 0 (3 bits), remaining 15 indices (4 bits each)
    bw.write(best_idxs[0] as u32, 3);
    for &idx in &best_idxs[1..] {
        bw.write(idx as u32, 4);
    }
    debug_assert_eq!(bw.pos, 128);
    bw.to_bytes()
}

/// Compress an `RGBA8` image (`w * h * 4` bytes) into BC7 Mode 6 (16 bytes per 4x4 block, 4x VRAM savings).
pub fn compress_rgba_to_bc7_mode6(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let bw = w.max(1).div_ceil(4);
    let bh = h.max(1).div_ceil(4);
    let mut out = Vec::with_capacity((bw * bh * 16) as usize);
    for by in 0..bh {
        for bx in 0..bw {
            let block = sample_block_rgba(w, h, rgba, bx, by);
            let encoded = encode_bc7_mode6_block(&block);
            out.extend_from_slice(&encoded);
        }
    }
    out
}

/// Decode a BC7 Mode 6 compressed buffer back into `RGBA8` (`w * h * 4` bytes) for CPU verification.
pub fn decode_bc7_mode6(w: u32, h: u32, bc7: &[u8]) -> Vec<u8> {
    let bw = w.max(1).div_ceil(4);
    let bh = h.max(1).div_ceil(4);
    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];

    for by in 0..bh {
        for bx in 0..bw {
            let b_off = ((by * bw + bx) as usize) * 16;
            if b_off + 16 > bc7.len() {
                continue;
            }
            let mut raw = [0u8; 16];
            raw.copy_from_slice(&bc7[b_off..b_off + 16]);
            let mut br = BitReader::from_bytes(&raw);
            let _mode = br.read(7);
            let mut ep0 = [0u32; 4];
            let mut ep1 = [0u32; 4];
            for c in 0..4 {
                ep0[c] = br.read(7);
                ep1[c] = br.read(7);
            }
            let p0 = br.read(1);
            let p1 = br.read(1);
            let mut f0 = [0i32; 4];
            let mut f1 = [0i32; 4];
            for c in 0..4 {
                f0[c] = ((ep0[c] << 1) | p0) as i32;
                f1[c] = ((ep1[c] << 1) | p1) as i32;
            }

            let mut idxs = [0usize; 16];
            idxs[0] = br.read(3) as usize;
            for idx in &mut idxs[1..] {
                *idx = br.read(4) as usize;
            }

            for py in 0..4u32 {
                let y = by * 4 + py;
                if y >= h {
                    continue;
                }
                for px in 0..4u32 {
                    let x = bx * 4 + px;
                    if x >= w {
                        continue;
                    }
                    let k = idxs[(py * 4 + px) as usize];
                    let dst = ((y * w + x) as usize) * 4;
                    for c in 0..4 {
                        out[dst + c] = bc7_interp4(f0[c], f1[c], k).clamp(0, 255) as u8;
                    }
                }
            }
        }
    }
    out
}

/// Upload an `RGBA8` image as real hardware `TextureFormat::Bc7RgbaUnormSrgb` when
/// `wgpu::Features::TEXTURE_COMPRESSION_BC` is enabled, or fall back to `Rgba8UnormSrgb`.
pub fn upload_bc7_texture_or_fallback(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> (wgpu::Texture, wgpu::TextureFormat) {
    let w = w.max(1);
    let h = h.max(1);
    if device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC) {
        let bw = w.div_ceil(4);
        let bh = h.div_ceil(4);
        let aligned_w = bw * 4;
        let aligned_h = bh * 4;
        let bc7 = compress_rgba_to_bc7_mode6(w, h, rgba);
        let format = wgpu::TextureFormat::Bc7RgbaUnormSrgb;
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-bc7-texture"),
            size: wgpu::Extent3d {
                width: aligned_w,
                height: aligned_h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &bc7,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bw * 16),
                rows_per_image: Some(bh),
            },
            wgpu::Extent3d {
                width: aligned_w,
                height: aligned_h,
                depth_or_array_layers: 1,
            },
        );
        (tex, format)
    } else {
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-rgba8-fallback-texture"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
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
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        (tex, format)
    }
}

// ---- `.apak` Binary Asset Bundle Cooker & Zero-Copy Reader ----

struct ApakPendingEntry {
    name: String,
    offset: u64,
    size: u64,
    checksum: u64,
}

/// Builder for `.apak` binary asset bundles (`APAK` magic + FNV-1a checksummed entries).
#[derive(Default)]
pub struct ApakWriter {
    payload: Vec<u8>,
    entries: Vec<ApakPendingEntry>,
}

impl ApakWriter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_entry(&mut self, name: &str, data: &[u8]) {
        // 16-byte header precedes payload
        let offset = 16u64 + self.payload.len() as u64;
        let size = data.len() as u64;
        let checksum = fnv1a_64(data);
        self.payload.extend_from_slice(data);
        self.entries.push(ApakPendingEntry {
            name: name.to_string(),
            offset,
            size,
            checksum,
        });
    }

    pub fn finish(self) -> Vec<u8> {
        let table_offset = 16u64 + self.payload.len() as u64;
        let mut out = Vec::with_capacity(table_offset as usize + self.entries.len() * 48);
        out.extend_from_slice(APAK_MAGIC);
        out.extend_from_slice(&APAK_VERSION.to_le_bytes());
        out.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        out.extend_from_slice(&(table_offset as u32).to_le_bytes());
        out.extend_from_slice(&self.payload);

        for e in &self.entries {
            let nb = e.name.as_bytes();
            out.extend_from_slice(&(nb.len() as u32).to_le_bytes());
            out.extend_from_slice(nb);
            out.extend_from_slice(&e.offset.to_le_bytes());
            out.extend_from_slice(&e.size.to_le_bytes());
            out.extend_from_slice(&e.checksum.to_le_bytes());
        }
        out
    }

    pub fn write_to_file(self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, self.finish())
    }
}

#[derive(Clone, Copy, Debug)]
struct ApakTocEntry {
    offset: usize,
    size: usize,
    checksum: u64,
}

/// Zero-copy streaming reader for `.apak` binary asset bundles.
pub struct ApakReader<'a> {
    bytes: &'a [u8],
    toc: HashMap<&'a str, ApakTocEntry>,
}

impl<'a> ApakReader<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, String> {
        if bytes.len() < 16 {
            return Err("APAK buffer shorter than 16-byte header".to_string());
        }
        if &bytes[0..4] != APAK_MAGIC {
            return Err("Invalid APAK magic".to_string());
        }
        let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if version != APAK_VERSION {
            return Err(format!("Unsupported APAK version {version}"));
        }
        let entry_count = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
        let table_offset = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
        if table_offset > bytes.len() {
            return Err("APAK table offset out of bounds".to_string());
        }

        let mut cursor = table_offset;
        let mut toc = HashMap::with_capacity(entry_count);
        for _ in 0..entry_count {
            if cursor + 4 > bytes.len() {
                return Err("Truncated APAK entry name length".to_string());
            }
            let name_len = u32::from_le_bytes([
                bytes[cursor],
                bytes[cursor + 1],
                bytes[cursor + 2],
                bytes[cursor + 3],
            ]) as usize;
            cursor += 4;
            if cursor + name_len + 24 > bytes.len() {
                return Err("Truncated APAK TOC entry".to_string());
            }
            let name = std::str::from_utf8(&bytes[cursor..cursor + name_len])
                .map_err(|e| format!("Invalid UTF-8 APAK entry name: {e}"))?;
            cursor += name_len;
            let offset = u64::from_le_bytes(
                bytes[cursor..cursor + 8]
                    .try_into()
                    .map_err(|_| "APAK offset slice".to_string())?,
            ) as usize;
            cursor += 8;
            let size = u64::from_le_bytes(
                bytes[cursor..cursor + 8]
                    .try_into()
                    .map_err(|_| "APAK size slice".to_string())?,
            ) as usize;
            cursor += 8;
            let checksum = u64::from_le_bytes(
                bytes[cursor..cursor + 8]
                    .try_into()
                    .map_err(|_| "APAK checksum slice".to_string())?,
            );
            cursor += 8;
            if offset.saturating_add(size) > table_offset {
                return Err(format!("APAK entry '{name}' exceeds payload bounds"));
            }
            toc.insert(
                name,
                ApakTocEntry {
                    offset,
                    size,
                    checksum,
                },
            );
        }
        Ok(Self { bytes, toc })
    }

    pub fn len(&self) -> usize {
        self.toc.len()
    }

    pub fn is_empty(&self) -> bool {
        self.toc.is_empty()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.toc.keys().copied()
    }

    /// Zero-copy lookup of `name` with FNV-1a integrity verification.
    pub fn get(&self, name: &str) -> Result<Option<&'a [u8]>, String> {
        let Some(entry) = self.toc.get(name) else {
            return Ok(None);
        };
        let slice = &self.bytes[entry.offset..entry.offset + entry.size];
        let actual = fnv1a_64(slice);
        if actual != entry.checksum {
            return Err(format!(
                "APAK checksum mismatch for '{name}': expected {:#018x}, got {:#018x}",
                entry.checksum, actual
            ));
        }
        Ok(Some(slice))
    }

    /// Verify checksums of all entries in the bundle.
    pub fn verify_all(&self) -> Result<(), String> {
        for &name in self.toc.keys() {
            let _ = self.get(name)?;
        }
        Ok(())
    }
}

// ---- Persistent On-Disk PSO Cache (`wgpu::PipelineCache`) ----

/// Shader-hash-keyed persistent on-disk pipeline cache manager.
#[derive(Clone, Debug)]
pub struct PsoDiskCache {
    cache_dir: PathBuf,
}

impl PsoDiskCache {
    pub fn new(cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            cache_dir: cache_dir.into(),
        }
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Deterministic shader-hash key for a WGSL module + pipeline tag.
    pub fn shader_key(wgsl_source: &str, tag: &str) -> String {
        let h_src = fnv1a_64(wgsl_source.as_bytes());
        let h_tag = fnv1a_64(tag.as_bytes());
        format!("{tag}_{:016x}_{:016x}", h_src, h_tag)
    }

    fn blob_path(&self, key: &str) -> PathBuf {
        self.cache_dir.join(format!("{key}.pso"))
    }

    pub fn load_blob(&self, key: &str) -> Option<Vec<u8>> {
        std::fs::read(self.blob_path(key)).ok()
    }

    pub fn save_blob(&self, key: &str, data: &[u8]) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.cache_dir)?;
        std::fs::write(self.blob_path(key), data)
    }

    /// Create a `wgpu::PipelineCache` backed by any existing on-disk blob when
    /// `wgpu::Features::PIPELINE_CACHE` is enabled on `device`.
    pub fn create_wgpu_cache(&self, device: &wgpu::Device, key: &str) -> Option<wgpu::PipelineCache> {
        if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
            return None;
        }
        let blob = self.load_blob(key);
        // SAFETY: wgpu validates the cache blob header/UUID and falls back safely when `fallback: true`.
        let cache = unsafe {
            device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                label: Some(key),
                data: blob.as_deref(),
                fallback: true,
            })
        };
        Some(cache)
    }

    /// Persist a `wgpu::PipelineCache` back to disk if the backend produced cache bytes.
    pub fn persist_wgpu_cache(
        &self,
        key: &str,
        cache: &wgpu::PipelineCache,
    ) -> std::io::Result<bool> {
        if let Some(bytes) = cache.get_data() {
            if !bytes.is_empty() {
                self.save_blob(key, &bytes)?;
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bc7_compression_psnr_and_4x_vram_savings() {
        let w = 64u32;
        let h = 64u32;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let fx = x as f32 / (w - 1) as f32;
                let fy = y as f32 / (h - 1) as f32;
                let r = (fx * 220.0 + (fy * std::f32::consts::TAU).sin() * 20.0)
                    .clamp(0.0, 255.0) as u8;
                let g = (fy * 210.0 + (fx * std::f32::consts::TAU).cos() * 20.0)
                    .clamp(0.0, 255.0) as u8;
                let b = ((1.0 - fx * 0.6) * 200.0).clamp(0.0, 255.0) as u8;
                let a = (180.0 + fx * 75.0).clamp(0.0, 255.0) as u8;
                rgba.extend_from_slice(&[r, g, b, a]);
            }
        }

        let bc1 = compress_rgba_to_bc1(w, h, &rgba);
        let bc4 = compress_rgba_to_bc4(w, h, &rgba);
        let bc7 = compress_rgba_to_bc7_mode6(w, h, &rgba);
        assert_eq!(bc1.len(), rgba.len() / 8, "BC1 must achieve 8x VRAM reduction");
        assert_eq!(bc4.len(), rgba.len() / 8, "BC4 must be 8 bytes per 4x4 block");
        assert_eq!(bc7.len(), rgba.len() / 4, "BC7 must achieve exact 4x VRAM reduction");

        let decoded = decode_bc7_mode6(w, h, &bc7);
        assert_eq!(decoded.len(), rgba.len());
        let mut mse = 0.0f64;
        for (&a, &b) in rgba.iter().zip(decoded.iter()) {
            let d = f64::from(a) - f64::from(b);
            mse += d * d;
        }
        mse /= rgba.len() as f64;
        let psnr = if mse <= 1e-12 {
            99.0
        } else {
            10.0 * (255.0f64 * 255.0 / mse).log10()
        };
        assert!(
            psnr > 30.0,
            "BC7 Mode 6 PSNR must exceed 30 dB, got {psnr:.2} dB (mse={mse:.3})"
        );
    }

    #[test]
    fn apak_bundle_round_trip_and_checksum() {
        let mut writer = ApakWriter::new();
        let mesh_blob = vec![0xABu8; 4096];
        let tex_blob = b"BC7_TEXTURE_PAYLOAD_TEST_1234567890".to_vec();
        writer.add_entry("meshes/hero.mesh", &mesh_blob);
        writer.add_entry("textures/albedo.bc7", &tex_blob);
        let bundle = writer.finish();

        let reader = ApakReader::open(&bundle).expect("open apak");
        assert_eq!(reader.len(), 2);
        reader.verify_all().expect("verify all");
        assert_eq!(reader.get("meshes/hero.mesh").unwrap(), Some(mesh_blob.as_slice()));
        assert_eq!(reader.get("textures/albedo.bc7").unwrap(), Some(tex_blob.as_slice()));
        assert_eq!(reader.get("missing.bin").unwrap(), None);

        // Corrupt a payload byte and confirm checksum detection
        let mut corrupted = bundle.clone();
        corrupted[24] ^= 0xFF;
        let bad_reader = ApakReader::open(&corrupted).expect("header still valid");
        assert!(bad_reader.get("meshes/hero.mesh").is_err());
    }

    #[test]
    fn pso_disk_cache_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "aether_pso_cache_test_{}",
            std::process::id()
        ));
        let cache = PsoDiskCache::new(&dir);
        let key = PsoDiskCache::shader_key("@vertex fn vs() {}", "pbr_main");
        let blob = b"AETHER_PSO_CACHE_BLOB_V1".to_vec();
        cache.save_blob(&key, &blob).expect("save blob");
        let loaded = cache.load_blob(&key).expect("load blob");
        assert_eq!(loaded, blob);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
