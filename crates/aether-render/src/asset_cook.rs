//! Pure-Rust BC1/BC4/BC6H/BC7 GPU Texture Compression, UDIM Virtual Texture Cooking,
//! `.apak` Streaming Asset Bundles, and Persistent On-Disk `wgpu::PipelineCache` (PSO Disk Cache).

#[cfg(test)]
use crate::pso::PsoDeviceExt;
use chacha20poly1305::aead::{Aead, Generate, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use half::f16;
use rayon::prelude::*;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// Magic bytes for Aether `.apak` binary asset bundles.
pub const APAK_MAGIC: &[u8; 4] = b"APAK";
/// Current unencrypted `.apak` binary format version.
pub const APAK_VERSION: u32 = 1;
/// ChaCha20-Poly1305 authenticated-encrypted `.apak` binary format version.
pub const APAK_ENCRYPTED_VERSION: u32 = 2;
const APAK_FLAG_ENCRYPTED: u32 = 1 << 0;
const APAK_V2_HEADER_LEN: usize = 32;
const APAK_V2_INNER_HEADER_LEN: u64 = 12;

/// Magic bytes for Aether precompiled shader bytecode bundles (`SHDR` v1).
pub const SHDR_MAGIC: &[u8; 4] = b"SHDR";
pub const SHDR_VERSION: u32 = 1;
pub const DEFAULT_SHADER_BUNDLE_ENTRY: &str = "shaders/precompiled.bundle";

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
            // The palette runs along the line f0 -> f1, so the distance to it is (almost) unimodal
            // in k: project the pixel onto the line and search a window around that guess instead
            // of all 16 entries (the cooker's hot loop). Degenerate lines fall back to all 16.
            let axis = [f1[0] - f0[0], f1[1] - f0[1], f1[2] - f0[2], f1[3] - f0[3]];
            let axis_len2: i64 = axis.iter().map(|&a| i64::from(a) * i64::from(a)).sum();
            for (i, p) in block.iter().enumerate() {
                let mut b_idx = 0usize;
                let mut b_err = i32::MAX;
                let (k_lo, k_hi) = if axis_len2 == 0 {
                    (0usize, 15usize)
                } else {
                    let mut dot = 0i64;
                    for c in 0..4 {
                        dot += i64::from(i32::from(p[c]) - f0[c]) * i64::from(axis[c]);
                    }
                    let guess = ((dot * 15 + axis_len2 / 2).div_euclid(axis_len2)).clamp(0, 15) as usize;
                    (guess.saturating_sub(2), (guess + 2).min(15))
                };
                for (k, pal) in palette.iter().enumerate().take(k_hi + 1).skip(k_lo) {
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

// ---- BC6H UF16 (`TextureFormat::Bc6hRgbUfloat`) Multi-Mode HDR Encoder & Decoder ----

#[inline]
fn bc6h_sanitize_f32_to_f16_bits(v: f32) -> u16 {
    if !v.is_finite() {
        return if v.is_sign_positive() && v.is_infinite() {
            f16::MAX.to_bits()
        } else {
            0
        };
    }
    let clamped = v.clamp(0.0, f16::MAX.to_f32());
    f16::from_f32(clamped).to_bits().min(0x7BFF)
}

#[inline]
fn bc6h_unquantize_ufloat(comp: u32, prec: u32) -> u32 {
    if prec >= 15 {
        comp
    } else if comp == 0 {
        0
    } else if comp == ((1u32 << prec) - 1) {
        0xFFFF
    } else {
        ((comp << 16) + 0x8000) >> prec
    }
}

#[inline]
fn bc6h_finish_unquantize_ufloat(q: u32) -> u16 {
    ((q * 31) >> 6).min(0x7BFF) as u16
}

#[inline]
fn bc6h_interp4_ufloat(u0: u32, u1: u32, idx: usize) -> u32 {
    let w = BC7_WEIGHTS4[idx] as u32;
    ((64 - w) * u0 + w * u1 + 32) >> 6
}

#[inline]
fn bc6h_f16_to_pre_unq(h: u16) -> u32 {
    (u32::from(h.min(0x7BFF)) << 6).div_ceil(31)
}

fn bc6h_quantize_prec(pre_unq: u32, orig_h: u16, prec: u32) -> u32 {
    let max_q = (1u32 << prec) - 1;
    if prec >= 16 {
        return pre_unq.min(max_q);
    }
    let orig_f = f16::from_bits(orig_h.min(0x7BFF)).to_f32();
    let est = ((pre_unq << prec) >> 16).min(max_q);
    let mut best = est;
    let mut best_err = f32::INFINITY;
    for cand in [est.saturating_sub(1), est, (est + 1).min(max_q)] {
        let dec_h = bc6h_finish_unquantize_ufloat(bc6h_unquantize_ufloat(cand, prec));
        let dec_f = f16::from_bits(dec_h).to_f32();
        let err = ((orig_f + 1e-3).ln() - (dec_f + 1e-3).ln()).abs();
        if err < best_err {
            best_err = err;
            best = cand;
        }
    }
    best
}

fn sample_block_rgb_f32(w: u32, h: u32, rgb: &[f32], bx: u32, by: u32) -> [[u16; 3]; 16] {
    let mut block = [[0u16; 3]; 16];
    let w_max = w.saturating_sub(1);
    let h_max = h.saturating_sub(1);
    for py in 0..4u32 {
        let y = (by * 4 + py).min(h_max);
        for px in 0..4u32 {
            let x = (bx * 4 + px).min(w_max);
            let idx = ((y * w + x) as usize) * 3;
            if idx + 2 < rgb.len() {
                block[(py * 4 + px) as usize] = [
                    bc6h_sanitize_f32_to_f16_bits(rgb[idx]),
                    bc6h_sanitize_f32_to_f16_bits(rgb[idx + 1]),
                    bc6h_sanitize_f32_to_f16_bits(rgb[idx + 2]),
                ];
            }
        }
    }
    block
}

#[inline]
fn sign_extend(val: u32, bits: u32) -> i32 {
    let sign_bit = 1u32 << (bits - 1);
    if (val & sign_bit) != 0 {
        val as i32 - (1i32 << bits)
    } else {
        val as i32
    }
}

#[inline]
fn bc6h_reverse_bits_n(val: u32, bits: u32) -> u32 {
    if bits <= 1 {
        val & ((1u32 << bits) - 1)
    } else {
        val.reverse_bits() >> (32 - bits)
    }
}

fn bc6h_eval_palette_and_indices(
    orig_f: &[[f32; 3]; 16],
    e0: [u32; 3],
    e1: [u32; 3],
    prec: u32,
) -> (f64, [usize; 16]) {
    let u0 = [
        bc6h_unquantize_ufloat(e0[0], prec),
        bc6h_unquantize_ufloat(e0[1], prec),
        bc6h_unquantize_ufloat(e0[2], prec),
    ];
    let u1 = [
        bc6h_unquantize_ufloat(e1[0], prec),
        bc6h_unquantize_ufloat(e1[1], prec),
        bc6h_unquantize_ufloat(e1[2], prec),
    ];
    let mut palette = [[0.0f32; 3]; 16];
    for (k, slot) in palette.iter_mut().enumerate() {
        for c in 0..3 {
            let h = bc6h_finish_unquantize_ufloat(bc6h_interp4_ufloat(u0[c], u1[c], k));
            slot[c] = f16::from_bits(h).to_f32();
        }
    }
    let mut idxs = [0usize; 16];
    let mut total_err = 0.0f64;
    for (i, p) in orig_f.iter().enumerate() {
        let lr0 = f64::from((p[0] + 1e-3).ln());
        let lg0 = f64::from((p[1] + 1e-3).ln());
        let lb0 = f64::from((p[2] + 1e-3).ln());
        let mut best_k = 0usize;
        let mut best_e = f64::INFINITY;
        for (k, pal) in palette.iter().enumerate() {
            let dr = lr0 - f64::from((pal[0] + 1e-3).ln());
            let dg = lg0 - f64::from((pal[1] + 1e-3).ln());
            let db = lb0 - f64::from((pal[2] + 1e-3).ln());
            let e = dr * dr + dg * dg + db * db;
            if e < best_e {
                best_e = e;
                best_k = k;
            }
        }
        idxs[i] = best_k;
        total_err += best_e;
    }
    (total_err, idxs)
}

fn encode_bc6h_ufloat_block(block: &[[u16; 3]; 16]) -> [u8; 16] {
    let mut orig_f = [[0.0f32; 3]; 16];
    let mut pre_unq = [[0.0f32; 3]; 16];
    let mut min_u = [65535.0f32; 3];
    let mut max_u = [0.0f32; 3];

    for (i, px) in block.iter().enumerate() {
        for c in 0..3 {
            orig_f[i][c] = f16::from_bits(px[c]).to_f32();
            let pu = bc6h_f16_to_pre_unq(px[c]) as f32;
            pre_unq[i][c] = pu;
            min_u[c] = min_u[c].min(pu);
            max_u[c] = max_u[c].max(pu);
        }
    }

    // Refine initial endpoints along the principal diagonal in pre_unq space.
    let axis = [max_u[0] - min_u[0], max_u[1] - min_u[1], max_u[2] - min_u[2]];
    let axis_len2 = axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2];
    let mut e0_f = min_u;
    let mut e1_f = max_u;
    if axis_len2 > 1.0 {
        let mut lo_proj = f32::INFINITY;
        let mut hi_proj = f32::NEG_INFINITY;
        let mut lo_i = 0usize;
        let mut hi_i = 0usize;
        for (i, pu) in pre_unq.iter().enumerate() {
            let proj = (pu[0] - min_u[0]) * axis[0]
                + (pu[1] - min_u[1]) * axis[1]
                + (pu[2] - min_u[2]) * axis[2];
            if proj < lo_proj {
                lo_proj = proj;
                lo_i = i;
            }
            if proj > hi_proj {
                hi_proj = proj;
                hi_i = i;
            }
        }
        e0_f = pre_unq[lo_i];
        e1_f = pre_unq[hi_i];
    }

    // 2 iterations of least-squares endpoint refinement in pre_unq UF16 integer space.
    for _ in 0..2 {
        let dir = [e1_f[0] - e0_f[0], e1_f[1] - e0_f[1], e1_f[2] - e0_f[2]];
        let denom = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2];
        if denom < 1e-4 {
            break;
        }
        let inv_denom = 1.0 / denom;
        let mut a00 = 0.0f32;
        let mut a01 = 0.0f32;
        let mut a11 = 0.0f32;
        let mut b0 = [0.0f32; 3];
        let mut b1 = [0.0f32; 3];
        for pu in &pre_unq {
            let proj = ((pu[0] - e0_f[0]) * dir[0]
                + (pu[1] - e0_f[1]) * dir[1]
                + (pu[2] - e0_f[2]) * dir[2])
                * inv_denom;
            let t = proj.clamp(0.0, 1.0);
            let idx = ((t * 15.0 + 0.5) as usize).min(15);
            let w1 = BC7_WEIGHTS4[idx] as f32 * (1.0 / 64.0);
            let w0 = 1.0 - w1;
            a00 += w0 * w0;
            a01 += w0 * w1;
            a11 += w1 * w1;
            for c in 0..3 {
                b0[c] += w0 * pu[c];
                b1[c] += w1 * pu[c];
            }
        }
        let det = a00 * a11 - a01 * a01;
        if det.abs() > 1e-4 {
            let inv_det = 1.0 / det;
            for c in 0..3 {
                e0_f[c] = ((a11 * b0[c] - a01 * b1[c]) * inv_det).clamp(0.0, 65535.0);
                e1_f[c] = ((a00 * b1[c] - a01 * b0[c]) * inv_det).clamp(0.0, 65535.0);
            }
        }
    }

    let quant_vec = |ef: [f32; 3], prec: u32| -> [u32; 3] {
        let mut out = [0u32; 3];
        for c in 0..3 {
            let pu = ef[c].round().clamp(0.0, 65535.0) as u32;
            let h = bc6h_finish_unquantize_ufloat(pu);
            out[c] = bc6h_quantize_prec(pu, h, prec);
        }
        out
    };

    // Mode 11: 5b(0b00011), ep=10, explicit (always available fallback)
    let mut m11_e0 = quant_vec(e0_f, 10);
    let mut m11_e1 = quant_vec(e1_f, 10);
    let (m11_err, mut m11_idxs) = bc6h_eval_palette_and_indices(&orig_f, m11_e0, m11_e1, 10);
    if m11_idxs[0] >= 8 {
        std::mem::swap(&mut m11_e0, &mut m11_e1);
        for idx in &mut m11_idxs {
            *idx = 15 - *idx;
        }
    }
    let mut best_err = m11_err;
    let mut best_bytes = {
        let mut bw = BitWriter::new();
        bw.write(0b00011, 5);
        bw.write(m11_e0[0], 10);
        bw.write(m11_e0[1], 10);
        bw.write(m11_e0[2], 10);
        bw.write(m11_e1[0], 10);
        bw.write(m11_e1[1], 10);
        bw.write(m11_e1[2], 10);
        bw.write(m11_idxs[0] as u32, 3);
        for &idx in &m11_idxs[1..] {
            bw.write(idx as u32, 4);
        }
        debug_assert_eq!(bw.pos, 128);
        bw.to_bytes()
    };

    // Evaluate signed delta Modes 12 (ep=11, d=9), 13 (ep=12, d=8), 14 (ep=16, d=4)
    for &(mode_id, prec, dbits) in &[(0b00111u32, 11u32, 9u32), (0b01011, 12, 8), (0b01111, 16, 4)] {
        let mut e0 = quant_vec(e0_f, prec);
        let mut e1 = quant_vec(e1_f, prec);
        let mask = (1u32 << prec) - 1;
        let half_wrap = 1i32 << (prec - 1);
        let full_wrap = 1i32 << prec;
        let max_sym_delta = (1i32 << (dbits - 1)) - 1;

        let compute_delta = |a: u32, b: u32| -> Option<i32> {
            let mut d = b as i32 - a as i32;
            if d >= half_wrap {
                d -= full_wrap;
            } else if d < -half_wrap {
                d += full_wrap;
            }
            if d.abs() <= max_sym_delta {
                Some(d)
            } else {
                None
            }
        };

        let Some(d0) = compute_delta(e0[0], e1[0]) else { continue; };
        let Some(d1) = compute_delta(e0[1], e1[1]) else { continue; };
        let Some(d2) = compute_delta(e0[2], e1[2]) else { continue; };
        let (err, mut idxs) = bc6h_eval_palette_and_indices(&orig_f, e0, e1, prec);
        if err >= best_err {
            continue;
        }
        let mut deltas = [d0, d1, d2];
        if idxs[0] >= 8 {
            std::mem::swap(&mut e0, &mut e1);
            for d in &mut deltas {
                *d = -*d;
            }
            for idx in &mut idxs {
                *idx = 15 - *idx;
            }
        }
        let dmask = (1u32 << dbits) - 1;
        let dx = (deltas[0] as u32) & dmask;
        let dy = (deltas[1] as u32) & dmask;
        let dz = (deltas[2] as u32) & dmask;
        let mut bw = BitWriter::new();
        bw.write(mode_id, 5);
        bw.write(e0[0] & 0x3FF, 10);
        bw.write(e0[1] & 0x3FF, 10);
        bw.write(e0[2] & 0x3FF, 10);
        let hi_bits = prec - 10;
        bw.write(dx, dbits);
        bw.write(bc6h_reverse_bits_n((e0[0] & mask) >> 10, hi_bits), hi_bits);
        bw.write(dy, dbits);
        bw.write(bc6h_reverse_bits_n((e0[1] & mask) >> 10, hi_bits), hi_bits);
        bw.write(dz, dbits);
        bw.write(bc6h_reverse_bits_n((e0[2] & mask) >> 10, hi_bits), hi_bits);
        bw.write(idxs[0] as u32, 3);
        for &idx in &idxs[1..] {
            bw.write(idx as u32, 4);
        }
        debug_assert_eq!(bw.pos, 128);
        best_err = err;
        best_bytes = bw.to_bytes();
    }

    best_bytes
}

/// Compress a linear HDR `RGB f32` image (`w * h * 3` floats) into `Bc6hRgbUfloat` (16 bytes per 4x4 block, 8x VRAM reduction vs `RGBA16F`).
pub fn compress_rgb_f32_to_bc6h_ufloat(w: u32, h: u32, rgb: &[f32]) -> Vec<u8> {
    let bw = w.max(1).div_ceil(4);
    let bh = h.max(1).div_ceil(4);
    let mut out = Vec::with_capacity((bw * bh * 16) as usize);
    for by in 0..bh {
        for bx in 0..bw {
            let block = sample_block_rgb_f32(w, h, rgb, bx, by);
            let encoded = encode_bc6h_ufloat_block(&block);
            out.extend_from_slice(&encoded);
        }
    }
    out
}

/// Compress a linear HDR `RGBA f16` image (`w * h * 4` `u16` bits) into `Bc6hRgbUfloat`.
pub fn compress_rgba_f16_to_bc6h_ufloat(w: u32, h: u32, rgba16: &[u16]) -> Vec<u8> {
    let px_count = (w as usize) * (h as usize);
    let mut rgb = vec![0.0f32; px_count * 3];
    for i in 0..px_count {
        let s = i * 4;
        if s + 2 < rgba16.len() {
            rgb[i * 3] = f16::from_bits(rgba16[s]).to_f32();
            rgb[i * 3 + 1] = f16::from_bits(rgba16[s + 1]).to_f32();
            rgb[i * 3 + 2] = f16::from_bits(rgba16[s + 2]).to_f32();
        }
    }
    compress_rgb_f32_to_bc6h_ufloat(w, h, &rgb)
}

/// Decode a `Bc6hRgbUfloat` compressed buffer (Modes 11-14) back into linear HDR `RGB f32` (`w * h * 3` floats).
pub fn decode_bc6h_ufloat(w: u32, h: u32, bc6h: &[u8]) -> Vec<f32> {
    let bw = w.max(1).div_ceil(4);
    let bh = h.max(1).div_ceil(4);
    let mut out = vec![0.0f32; (w as usize) * (h as usize) * 3];

    for by in 0..bh {
        for bx in 0..bw {
            let b_off = ((by * bw + bx) as usize) * 16;
            if b_off + 16 > bc6h.len() {
                continue;
            }
            let mut raw = [0u8; 16];
            raw.copy_from_slice(&bc6h[b_off..b_off + 16]);
            let mut br = BitReader::from_bytes(&raw);
            let mode = br.read(5);
            let (e0, e1, prec) = match mode {
                0b00011 => {
                    let e0 = [br.read(10), br.read(10), br.read(10)];
                    let e1 = [br.read(10), br.read(10), br.read(10)];
                    (e0, e1, 10u32)
                }
                0b00111 | 0b01011 | 0b01111 => {
                    let (p, dbits) = match mode {
                        0b00111 => (11u32, 9u32),
                        0b01011 => (12u32, 8u32),
                        _ => (16u32, 4u32),
                    };
                    let r0_lo = br.read(10);
                    let g0_lo = br.read(10);
                    let b0_lo = br.read(10);
                    let hi_bits = p - 10;
                    let rx = br.read(dbits);
                    let r0_hi = bc6h_reverse_bits_n(br.read(hi_bits), hi_bits);
                    let gx = br.read(dbits);
                    let g0_hi = bc6h_reverse_bits_n(br.read(hi_bits), hi_bits);
                    let bx_d = br.read(dbits);
                    let b0_hi = bc6h_reverse_bits_n(br.read(hi_bits), hi_bits);

                    let mask = (1u32 << p) - 1;
                    let e0 = [
                        r0_lo | (r0_hi << 10),
                        g0_lo | (g0_hi << 10),
                        b0_lo | (b0_hi << 10),
                    ];
                    let e1 = [
                        ((e0[0] as i32 + sign_extend(rx, dbits)) as u32) & mask,
                        ((e0[1] as i32 + sign_extend(gx, dbits)) as u32) & mask,
                        ((e0[2] as i32 + sign_extend(bx_d, dbits)) as u32) & mask,
                    ];
                    (e0, e1, p)
                }
                _ => continue,
            };

            let u0 = [
                bc6h_unquantize_ufloat(e0[0], prec),
                bc6h_unquantize_ufloat(e0[1], prec),
                bc6h_unquantize_ufloat(e0[2], prec),
            ];
            let u1 = [
                bc6h_unquantize_ufloat(e1[0], prec),
                bc6h_unquantize_ufloat(e1[1], prec),
                bc6h_unquantize_ufloat(e1[2], prec),
            ];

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
                    let dst = ((y * w + x) as usize) * 3;
                    for c in 0..3 {
                        let bits = bc6h_finish_unquantize_ufloat(bc6h_interp4_ufloat(u0[c], u1[c], k));
                        out[dst + c] = f16::from_bits(bits).to_f32();
                    }
                }
            }
        }
    }
    out
}

/// Upload a linear HDR `RGB f32` image as hardware `TextureFormat::Bc6hRgbUfloat` when
/// `wgpu::Features::TEXTURE_COMPRESSION_BC` is enabled, or fall back to `Rgba16Float`.
pub fn upload_bc6h_texture_or_fallback(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    w: u32,
    h: u32,
    rgb_f32: &[f32],
) -> (wgpu::Texture, wgpu::TextureFormat) {
    let w = w.max(1);
    let h = h.max(1);
    if device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC) {
        let bw = w.div_ceil(4);
        let bh = h.div_ceil(4);
        let aligned_w = bw * 4;
        let aligned_h = bh * 4;
        let bc6h = compress_rgb_f32_to_bc6h_ufloat(w, h, rgb_f32);
        let format = wgpu::TextureFormat::Bc6hRgbUfloat;
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-bc6h-texture"),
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
            &bc6h,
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
        let format = wgpu::TextureFormat::Rgba16Float;
        let px_count = (w as usize) * (h as usize);
        let mut rgba16 = Vec::with_capacity(px_count * 4);
        let one_f16 = f16::from_f32(1.0).to_bits();
        for i in 0..px_count {
            let s = i * 3;
            let (r, g, b) = if s + 2 < rgb_f32.len() {
                (
                    bc6h_sanitize_f32_to_f16_bits(rgb_f32[s]),
                    bc6h_sanitize_f32_to_f16_bits(rgb_f32[s + 1]),
                    bc6h_sanitize_f32_to_f16_bits(rgb_f32[s + 2]),
                )
            } else {
                (0, 0, 0)
            };
            rgba16.extend_from_slice(&[r, g, b, one_f16]);
        }
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-rgba16f-fallback-texture"),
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
            bytemuck::cast_slice(&rgba16),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 8),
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

// ---- UDIM Multi-Tile Virtual Texture Layout & Rayon Cooker ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UdimTileCoord {
    pub u_tile: u16,
    pub v_tile: u16,
}

impl UdimTileCoord {
    pub fn to_udim_id(self) -> u16 {
        1001 + self.u_tile + self.v_tile * 10
    }

    pub fn from_udim_id(udim: u16) -> Result<Self, String> {
        if !(1001..=1099).contains(&udim) {
            return Err(format!("UDIM id {udim} outside supported 1001..=1099 range"));
        }
        let off = udim - 1001;
        Ok(Self {
            u_tile: off % 10,
            v_tile: off / 10,
        })
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VTexCookFormat {
    Bc7RgbaUnormSrgb = 0,
    Bc7RgbaUnorm = 1,
    Bc6hRgbUfloat = 2,
    Rgba8UnormSrgb = 3,
    Rgba8Unorm = 4,
    Rgba16Float = 5,
}

impl VTexCookFormat {
    pub fn from_u8(v: u8) -> Result<Self, String> {
        match v {
            0 => Ok(Self::Bc7RgbaUnormSrgb),
            1 => Ok(Self::Bc7RgbaUnorm),
            2 => Ok(Self::Bc6hRgbUfloat),
            3 => Ok(Self::Rgba8UnormSrgb),
            4 => Ok(Self::Rgba8Unorm),
            5 => Ok(Self::Rgba16Float),
            _ => Err(format!("Unsupported VTexCookFormat discriminant {v}")),
        }
    }

    pub fn is_bc(self) -> bool {
        matches!(self, Self::Bc7RgbaUnormSrgb | Self::Bc7RgbaUnorm | Self::Bc6hRgbUfloat)
    }

    pub fn is_hdr(self) -> bool {
        matches!(self, Self::Bc6hRgbUfloat | Self::Rgba16Float)
    }

    pub fn is_srgb(self) -> bool {
        matches!(self, Self::Bc7RgbaUnormSrgb | Self::Rgba8UnormSrgb)
    }

    pub fn to_wgpu(self, has_bc: bool) -> wgpu::TextureFormat {
        match (self, has_bc) {
            (Self::Bc7RgbaUnormSrgb, true) => wgpu::TextureFormat::Bc7RgbaUnormSrgb,
            (Self::Bc7RgbaUnorm, true) => wgpu::TextureFormat::Bc7RgbaUnorm,
            (Self::Bc6hRgbUfloat, true) => wgpu::TextureFormat::Bc6hRgbUfloat,
            (Self::Bc7RgbaUnormSrgb, false) | (Self::Rgba8UnormSrgb, _) => {
                wgpu::TextureFormat::Rgba8UnormSrgb
            }
            (Self::Bc7RgbaUnorm, false) | (Self::Rgba8Unorm, _) => {
                wgpu::TextureFormat::Rgba8Unorm
            }
            (Self::Bc6hRgbUfloat, false) | (Self::Rgba16Float, _) => {
                wgpu::TextureFormat::Rgba16Float
            }
        }
    }

    pub fn bytes_per_tile(self, padded_tile: u32, has_bc: bool) -> u64 {
        let fmt = self.to_wgpu(has_bc);
        match fmt {
            wgpu::TextureFormat::Bc7RgbaUnormSrgb
            | wgpu::TextureFormat::Bc7RgbaUnorm
            | wgpu::TextureFormat::Bc6hRgbUfloat => {
                let bw = u64::from(padded_tile.div_ceil(4));
                bw * bw * 16
            }
            wgpu::TextureFormat::Rgba16Float => u64::from(padded_tile) * u64::from(padded_tile) * 8,
            _ => u64::from(padded_tile) * u64::from(padded_tile) * 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VTexTileConfig {
    pub page_size: u32,
    pub border_px: u32,
}

impl Default for VTexTileConfig {
    fn default() -> Self {
        Self {
            page_size: 128,
            border_px: 4,
        }
    }
}

impl VTexTileConfig {
    pub fn validate(self) -> Result<(), String> {
        if self.page_size < 16 || !self.page_size.is_multiple_of(4) {
            return Err(format!(
                "VTexTileConfig.page_size ({}) must be >= 16 and a multiple of 4",
                self.page_size
            ));
        }
        if !self.border_px.is_multiple_of(4) {
            return Err(format!(
                "VTexTileConfig.border_px ({}) must be a multiple of 4",
                self.border_px
            ));
        }
        Ok(())
    }

    pub fn padded_page_size(self) -> u32 {
        self.page_size + self.border_px * 2
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VTexPageEntry {
    pub udim: u16,
    pub mip: u8,
    pub page_x: u16,
    pub page_y: u16,
    pub pixel_w: u32,
    pub pixel_h: u32,
    pub data_offset: u64,
    pub data_size: u64,
    pub checksum: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UdimVirtualTextureDesc {
    pub name: String,
    pub format: VTexCookFormat,
    pub tile_width: u32,
    pub tile_height: u32,
    pub mip_levels: u32,
    pub page_size: u32,
    pub border_px: u32,
    pub udims: Vec<u16>,
    pub pages: Vec<VTexPageEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CookedUdimVirtualTexture {
    pub desc: UdimVirtualTextureDesc,
    pub payload: Vec<u8>,
}

fn srgb_u8_to_linear(c: u8) -> f32 {
    // 256-entry table: the mip generator calls this four times per output texel.
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0f32; 256];
        for (i, v) in t.iter_mut().enumerate() {
            let s = i as f32 / 255.0;
            *v = if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) };
        }
        t
    })[usize::from(c)]
}

fn linear_to_srgb_u8(l: f32) -> u8 {
    let l = l.clamp(0.0, 1.0);
    let s = if l <= 0.0031308 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

fn downsample_rgba8_mip(w: u32, h: u32, src: &[u8], srgb: bool) -> (u32, u32, Vec<u8>) {
    let nw = (w / 2).max(1);
    let nh = (h / 2).max(1);
    let mut dst = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        let sy0 = (y * 2).min(h - 1);
        let sy1 = (y * 2 + 1).min(h - 1);
        for x in 0..nw {
            let sx0 = (x * 2).min(w - 1);
            let sx1 = (x * 2 + 1).min(w - 1);
            let coords = [(sx0, sy0), (sx1, sy0), (sx0, sy1), (sx1, sy1)];
            let mut acc = [0.0f32; 4];
            for &(cx, cy) in &coords {
                let i = ((cy * w + cx) as usize) * 4;
                if srgb {
                    acc[0] += srgb_u8_to_linear(src[i]);
                    acc[1] += srgb_u8_to_linear(src[i + 1]);
                    acc[2] += srgb_u8_to_linear(src[i + 2]);
                } else {
                    acc[0] += f32::from(src[i]);
                    acc[1] += f32::from(src[i + 1]);
                    acc[2] += f32::from(src[i + 2]);
                }
                acc[3] += f32::from(src[i + 3]);
            }
            if srgb {
                dst.push(linear_to_srgb_u8(acc[0] * 0.25));
                dst.push(linear_to_srgb_u8(acc[1] * 0.25));
                dst.push(linear_to_srgb_u8(acc[2] * 0.25));
            } else {
                dst.push((acc[0] * 0.25 + 0.5).clamp(0.0, 255.0) as u8);
                dst.push((acc[1] * 0.25 + 0.5).clamp(0.0, 255.0) as u8);
                dst.push((acc[2] * 0.25 + 0.5).clamp(0.0, 255.0) as u8);
            }
            dst.push((acc[3] * 0.25 + 0.5).clamp(0.0, 255.0) as u8);
        }
    }
    (nw, nh, dst)
}

fn downsample_rgb_f32_mip(w: u32, h: u32, src: &[f32]) -> (u32, u32, Vec<f32>) {
    let nw = (w / 2).max(1);
    let nh = (h / 2).max(1);
    let mut dst = Vec::with_capacity((nw * nh * 3) as usize);
    for y in 0..nh {
        let sy0 = (y * 2).min(h - 1);
        let sy1 = (y * 2 + 1).min(h - 1);
        for x in 0..nw {
            let sx0 = (x * 2).min(w - 1);
            let sx1 = (x * 2 + 1).min(w - 1);
            let coords = [(sx0, sy0), (sx1, sy0), (sx0, sy1), (sx1, sy1)];
            let mut acc = [0.0f32; 3];
            for &(cx, cy) in &coords {
                let i = ((cy * w + cx) as usize) * 3;
                acc[0] += src[i].max(0.0);
                acc[1] += src[i + 1].max(0.0);
                acc[2] += src[i + 2].max(0.0);
            }
            dst.push(acc[0] * 0.25);
            dst.push(acc[1] * 0.25);
            dst.push(acc[2] * 0.25);
        }
    }
    (nw, nh, dst)
}

struct PendingPageCook<T> {
    udim: u16,
    mip: u8,
    page_x: u16,
    page_y: u16,
    pixel_w: u32,
    pixel_h: u32,
    upload_w: u32,
    upload_h: u32,
    pixels: T,
}

/// Cook multiple UDIM tiles (`RGBA8`) into a mip-mapped, border-padded virtual texture payload in parallel via `rayon`.
pub fn cook_udim_tiles_rgba8(
    name: &str,
    tiles: &[(u16, u32, u32, &[u8])],
    format: VTexCookFormat,
    tile_cfg: VTexTileConfig,
    max_mip_levels: u32,
) -> Result<CookedUdimVirtualTexture, String> {
    tile_cfg.validate()?;
    if format.is_hdr() {
        return Err("cook_udim_tiles_rgba8 requires an LDR RGBA8/BC7 VTexCookFormat".to_string());
    }
    if tiles.is_empty() {
        return Err("cook_udim_tiles_rgba8 requires at least one UDIM tile".to_string());
    }
    let tile_w = tiles[0].1.max(1);
    let tile_h = tiles[0].2.max(1);
    let mut seen = HashSet::new();
    let mut udims = Vec::with_capacity(tiles.len());
    for &(udim, w, h, rgba) in tiles {
        let _ = UdimTileCoord::from_udim_id(udim)?;
        if !seen.insert(udim) {
            return Err(format!("Duplicate UDIM tile {udim}"));
        }
        if w != tile_w || h != tile_h {
            return Err(format!(
                "All UDIM tiles must share dimensions ({tile_w}x{tile_h}), got {w}x{h} for UDIM {udim}"
            ));
        }
        if rgba.len() != (w as usize) * (h as usize) * 4 {
            return Err(format!("Invalid RGBA8 buffer length for UDIM {udim}"));
        }
        udims.push(udim);
    }

    let max_dim = tile_w.max(tile_h);
    let full_mips = 32 - max_dim.leading_zeros();
    let mip_levels = full_mips.min(max_mip_levels.max(1)).clamp(1, 12);
    let srgb = format.is_srgb();

    let mut jobs: Vec<PendingPageCook<Vec<u8>>> = Vec::new();
    for &(udim, _, _, rgba) in tiles {
        let mut cur_w = tile_w;
        let mut cur_h = tile_h;
        let mut cur_data = rgba.to_vec();
        for mip in 0..mip_levels {
            let pages_x = cur_w.div_ceil(tile_cfg.page_size);
            let pages_y = cur_h.div_ceil(tile_cfg.page_size);
            for py in 0..pages_y {
                for px in 0..pages_x {
                    let x0 = px * tile_cfg.page_size;
                    let y0 = py * tile_cfg.page_size;
                    let eff_w = tile_cfg.page_size.min(cur_w - x0);
                    let eff_h = tile_cfg.page_size.min(cur_h - y0);
                    let raw_w = eff_w + tile_cfg.border_px * 2;
                    let raw_h = eff_h + tile_cfg.border_px * 2;
                    let upload_w = if format.is_bc() { raw_w.div_ceil(4) * 4 } else { raw_w };
                    let upload_h = if format.is_bc() { raw_h.div_ceil(4) * 4 } else { raw_h };
                    let mut page_rgba = Vec::with_capacity((upload_w * upload_h * 4) as usize);
                    for ly in 0..upload_h {
                        let sy = (y0 as i64 + ly as i64 - tile_cfg.border_px as i64)
                            .clamp(0, (cur_h - 1) as i64) as u32;
                        for lx in 0..upload_w {
                            let sx = (x0 as i64 + lx as i64 - tile_cfg.border_px as i64)
                                .clamp(0, (cur_w - 1) as i64) as u32;
                            let idx = ((sy * cur_w + sx) as usize) * 4;
                            page_rgba.extend_from_slice(&cur_data[idx..idx + 4]);
                        }
                    }
                    jobs.push(PendingPageCook {
                        udim,
                        mip: mip as u8,
                        page_x: px as u16,
                        page_y: py as u16,
                        pixel_w: upload_w,
                        pixel_h: upload_h,
                        upload_w,
                        upload_h,
                        pixels: page_rgba,
                    });
                }
            }
            if mip + 1 < mip_levels {
                let (nw, nh, next) = downsample_rgba8_mip(cur_w, cur_h, &cur_data, srgb);
                cur_w = nw;
                cur_h = nh;
                cur_data = next;
            }
        }
    }

    let cooked_chunks: Vec<(VTexPageEntry, Vec<u8>)> = jobs
        .into_par_iter()
        .map(|job| {
            let encoded = match format {
                VTexCookFormat::Bc7RgbaUnormSrgb | VTexCookFormat::Bc7RgbaUnorm => {
                    compress_rgba_to_bc7_mode6(job.upload_w, job.upload_h, &job.pixels)
                }
                _ => job.pixels,
            };
            let checksum = fnv1a_64(&encoded);
            let entry = VTexPageEntry {
                udim: job.udim,
                mip: job.mip,
                page_x: job.page_x,
                page_y: job.page_y,
                pixel_w: job.pixel_w,
                pixel_h: job.pixel_h,
                data_offset: 0,
                data_size: encoded.len() as u64,
                checksum,
            };
            (entry, encoded)
        })
        .collect();

    let mut payload = Vec::new();
    let mut pages = Vec::with_capacity(cooked_chunks.len());
    for (mut entry, bytes) in cooked_chunks {
        entry.data_offset = payload.len() as u64;
        payload.extend_from_slice(&bytes);
        pages.push(entry);
    }

    Ok(CookedUdimVirtualTexture {
        desc: UdimVirtualTextureDesc {
            name: name.to_string(),
            format,
            tile_width: tile_w,
            tile_height: tile_h,
            mip_levels,
            page_size: tile_cfg.page_size,
            border_px: tile_cfg.border_px,
            udims,
            pages,
        },
        payload,
    })
}

/// Cook multiple HDR UDIM tiles (`RGB f32`) into a mip-mapped, border-padded BC6H/RGBA16F virtual texture payload in parallel via `rayon`.
pub fn cook_udim_tiles_hdr_f32(
    name: &str,
    tiles: &[(u16, u32, u32, &[f32])],
    format: VTexCookFormat,
    tile_cfg: VTexTileConfig,
    max_mip_levels: u32,
) -> Result<CookedUdimVirtualTexture, String> {
    tile_cfg.validate()?;
    if !format.is_hdr() {
        return Err("cook_udim_tiles_hdr_f32 requires Bc6hRgbUfloat or Rgba16Float".to_string());
    }
    if tiles.is_empty() {
        return Err("cook_udim_tiles_hdr_f32 requires at least one UDIM tile".to_string());
    }
    let tile_w = tiles[0].1.max(1);
    let tile_h = tiles[0].2.max(1);
    let mut seen = HashSet::new();
    let mut udims = Vec::with_capacity(tiles.len());
    for &(udim, w, h, rgb) in tiles {
        let _ = UdimTileCoord::from_udim_id(udim)?;
        if !seen.insert(udim) {
            return Err(format!("Duplicate UDIM tile {udim}"));
        }
        if w != tile_w || h != tile_h {
            return Err(format!(
                "All UDIM tiles must share dimensions ({tile_w}x{tile_h}), got {w}x{h} for UDIM {udim}"
            ));
        }
        if rgb.len() != (w as usize) * (h as usize) * 3 {
            return Err(format!("Invalid RGB f32 buffer length for UDIM {udim}"));
        }
        udims.push(udim);
    }

    let max_dim = tile_w.max(tile_h);
    let full_mips = 32 - max_dim.leading_zeros();
    let mip_levels = full_mips.min(max_mip_levels.max(1)).clamp(1, 12);

    let mut jobs: Vec<PendingPageCook<Vec<f32>>> = Vec::new();
    for &(udim, _, _, rgb) in tiles {
        let mut cur_w = tile_w;
        let mut cur_h = tile_h;
        let mut cur_data = rgb.to_vec();
        for mip in 0..mip_levels {
            let pages_x = cur_w.div_ceil(tile_cfg.page_size);
            let pages_y = cur_h.div_ceil(tile_cfg.page_size);
            for py in 0..pages_y {
                for px in 0..pages_x {
                    let x0 = px * tile_cfg.page_size;
                    let y0 = py * tile_cfg.page_size;
                    let eff_w = tile_cfg.page_size.min(cur_w - x0);
                    let eff_h = tile_cfg.page_size.min(cur_h - y0);
                    let raw_w = eff_w + tile_cfg.border_px * 2;
                    let raw_h = eff_h + tile_cfg.border_px * 2;
                    let upload_w = if format.is_bc() { raw_w.div_ceil(4) * 4 } else { raw_w };
                    let upload_h = if format.is_bc() { raw_h.div_ceil(4) * 4 } else { raw_h };
                    let mut page_rgb = Vec::with_capacity((upload_w * upload_h * 3) as usize);
                    for ly in 0..upload_h {
                        let sy = (y0 as i64 + ly as i64 - tile_cfg.border_px as i64)
                            .clamp(0, (cur_h - 1) as i64) as u32;
                        for lx in 0..upload_w {
                            let sx = (x0 as i64 + lx as i64 - tile_cfg.border_px as i64)
                                .clamp(0, (cur_w - 1) as i64) as u32;
                            let idx = ((sy * cur_w + sx) as usize) * 3;
                            page_rgb.extend_from_slice(&cur_data[idx..idx + 3]);
                        }
                    }
                    jobs.push(PendingPageCook {
                        udim,
                        mip: mip as u8,
                        page_x: px as u16,
                        page_y: py as u16,
                        pixel_w: upload_w,
                        pixel_h: upload_h,
                        upload_w,
                        upload_h,
                        pixels: page_rgb,
                    });
                }
            }
            if mip + 1 < mip_levels {
                let (nw, nh, next) = downsample_rgb_f32_mip(cur_w, cur_h, &cur_data);
                cur_w = nw;
                cur_h = nh;
                cur_data = next;
            }
        }
    }

    let cooked_chunks: Vec<(VTexPageEntry, Vec<u8>)> = jobs
        .into_par_iter()
        .map(|job| {
            let encoded = match format {
                VTexCookFormat::Bc6hRgbUfloat => {
                    compress_rgb_f32_to_bc6h_ufloat(job.upload_w, job.upload_h, &job.pixels)
                }
                _ => {
                    let px_count = (job.upload_w as usize) * (job.upload_h as usize);
                    let mut rgba16 = Vec::with_capacity(px_count * 4);
                    let one = f16::from_f32(1.0).to_bits();
                    for i in 0..px_count {
                        let s = i * 3;
                        rgba16.push(bc6h_sanitize_f32_to_f16_bits(job.pixels[s]));
                        rgba16.push(bc6h_sanitize_f32_to_f16_bits(job.pixels[s + 1]));
                        rgba16.push(bc6h_sanitize_f32_to_f16_bits(job.pixels[s + 2]));
                        rgba16.push(one);
                    }
                    bytemuck::cast_slice(&rgba16).to_vec()
                }
            };
            let checksum = fnv1a_64(&encoded);
            let entry = VTexPageEntry {
                udim: job.udim,
                mip: job.mip,
                page_x: job.page_x,
                page_y: job.page_y,
                pixel_w: job.pixel_w,
                pixel_h: job.pixel_h,
                data_offset: 0,
                data_size: encoded.len() as u64,
                checksum,
            };
            (entry, encoded)
        })
        .collect();

    let mut payload = Vec::new();
    let mut pages = Vec::with_capacity(cooked_chunks.len());
    for (mut entry, bytes) in cooked_chunks {
        entry.data_offset = payload.len() as u64;
        payload.extend_from_slice(&bytes);
        pages.push(entry);
    }

    Ok(CookedUdimVirtualTexture {
        desc: UdimVirtualTextureDesc {
            name: name.to_string(),
            format,
            tile_width: tile_w,
            tile_height: tile_h,
            mip_levels,
            page_size: tile_cfg.page_size,
            border_px: tile_cfg.border_px,
            udims,
            pages,
        },
        payload,
    })
}

const VTEX_MANIFEST_MAGIC: &[u8; 4] = b"VTEX";
const VTEX_MANIFEST_VERSION: u32 = 1;

impl CookedUdimVirtualTexture {
    pub fn page_bytes(&self, entry: &VTexPageEntry) -> Option<&[u8]> {
        let start = entry.data_offset as usize;
        let end = start.checked_add(entry.data_size as usize)?;
        self.payload.get(start..end)
    }

    /// Pack this cooked UDIM virtual texture into an existing `.apak` v1 writer under `prefix`.
    pub fn pack_into_apak(&self, writer: &mut ApakWriter, prefix: &str) {
        let mut manifest = Vec::with_capacity(64 + self.desc.pages.len() * 40);
        manifest.extend_from_slice(VTEX_MANIFEST_MAGIC);
        manifest.extend_from_slice(&VTEX_MANIFEST_VERSION.to_le_bytes());
        let name_b = self.desc.name.as_bytes();
        manifest.extend_from_slice(&(name_b.len() as u32).to_le_bytes());
        manifest.extend_from_slice(name_b);
        manifest.push(self.desc.format as u8);
        manifest.extend_from_slice(&self.desc.tile_width.to_le_bytes());
        manifest.extend_from_slice(&self.desc.tile_height.to_le_bytes());
        manifest.extend_from_slice(&self.desc.mip_levels.to_le_bytes());
        manifest.extend_from_slice(&self.desc.page_size.to_le_bytes());
        manifest.extend_from_slice(&self.desc.border_px.to_le_bytes());
        manifest.extend_from_slice(&(self.desc.udims.len() as u32).to_le_bytes());
        for &u in &self.desc.udims {
            manifest.extend_from_slice(&u.to_le_bytes());
        }
        manifest.extend_from_slice(&(self.desc.pages.len() as u32).to_le_bytes());
        for p in &self.desc.pages {
            manifest.extend_from_slice(&p.udim.to_le_bytes());
            manifest.push(p.mip);
            manifest.push(0);
            manifest.extend_from_slice(&p.page_x.to_le_bytes());
            manifest.extend_from_slice(&p.page_y.to_le_bytes());
            manifest.extend_from_slice(&p.pixel_w.to_le_bytes());
            manifest.extend_from_slice(&p.pixel_h.to_le_bytes());
            manifest.extend_from_slice(&p.data_offset.to_le_bytes());
            manifest.extend_from_slice(&p.data_size.to_le_bytes());
            manifest.extend_from_slice(&p.checksum.to_le_bytes());
        }
        writer.add_entry(&format!("{prefix}.vtex.manifest"), &manifest);
        writer.add_entry(&format!("{prefix}.vtex.pages"), &self.payload);
    }

    /// Load and integrity-verify a cooked UDIM virtual texture from an `.apak` v1 reader.
    pub fn load_from_apak(reader: &ApakReader<'_>, prefix: &str) -> Result<Self, String> {
        let manifest = reader
            .get(&format!("{prefix}.vtex.manifest"))?
            .ok_or_else(|| format!("Missing VTEX manifest '{prefix}.vtex.manifest' in APAK"))?;
        let payload = reader
            .get(&format!("{prefix}.vtex.pages"))?
            .ok_or_else(|| format!("Missing VTEX pages '{prefix}.vtex.pages' in APAK"))?
            .to_vec();

        let mut c = 0usize;
        let read_u32 = |buf: &[u8], cur: &mut usize| -> Result<u32, String> {
            if *cur + 4 > buf.len() {
                return Err("Truncated VTEX manifest".to_string());
            }
            let v = u32::from_le_bytes(buf[*cur..*cur + 4].try_into().unwrap());
            *cur += 4;
            Ok(v)
        };
        let read_u16 = |buf: &[u8], cur: &mut usize| -> Result<u16, String> {
            if *cur + 2 > buf.len() {
                return Err("Truncated VTEX manifest".to_string());
            }
            let v = u16::from_le_bytes(buf[*cur..*cur + 2].try_into().unwrap());
            *cur += 2;
            Ok(v)
        };
        let read_u64 = |buf: &[u8], cur: &mut usize| -> Result<u64, String> {
            if *cur + 8 > buf.len() {
                return Err("Truncated VTEX manifest".to_string());
            }
            let v = u64::from_le_bytes(buf[*cur..*cur + 8].try_into().unwrap());
            *cur += 8;
            Ok(v)
        };

        if manifest.len() < 12 || &manifest[0..4] != VTEX_MANIFEST_MAGIC {
            return Err("Invalid VTEX manifest magic".to_string());
        }
        c += 4;
        let version = read_u32(manifest, &mut c)?;
        if version != VTEX_MANIFEST_VERSION {
            return Err(format!("Unsupported VTEX manifest version {version}"));
        }
        let name_len = read_u32(manifest, &mut c)? as usize;
        if c + name_len + 1 > manifest.len() {
            return Err("Truncated VTEX name".to_string());
        }
        let name = std::str::from_utf8(&manifest[c..c + name_len])
            .map_err(|e| format!("Invalid UTF-8 VTEX name: {e}"))?
            .to_string();
        c += name_len;
        let format = VTexCookFormat::from_u8(manifest[c])?;
        c += 1;
        let tile_width = read_u32(manifest, &mut c)?;
        let tile_height = read_u32(manifest, &mut c)?;
        let mip_levels = read_u32(manifest, &mut c)?;
        let page_size = read_u32(manifest, &mut c)?;
        let border_px = read_u32(manifest, &mut c)?;
        let udim_count = read_u32(manifest, &mut c)? as usize;
        let mut udims = Vec::with_capacity(udim_count);
        for _ in 0..udim_count {
            udims.push(read_u16(manifest, &mut c)?);
        }
        let page_count = read_u32(manifest, &mut c)? as usize;
        let mut pages = Vec::with_capacity(page_count);
        for _ in 0..page_count {
            let udim = read_u16(manifest, &mut c)?;
            if c + 2 > manifest.len() {
                return Err("Truncated VTEX page entry".to_string());
            }
            let mip = manifest[c];
            c += 2;
            let page_x = read_u16(manifest, &mut c)?;
            let page_y = read_u16(manifest, &mut c)?;
            let pixel_w = read_u32(manifest, &mut c)?;
            let pixel_h = read_u32(manifest, &mut c)?;
            let data_offset = read_u64(manifest, &mut c)?;
            let data_size = read_u64(manifest, &mut c)?;
            let checksum = read_u64(manifest, &mut c)?;
            let end = data_offset
                .checked_add(data_size)
                .ok_or_else(|| "VTEX page offset overflow".to_string())?;
            if end > payload.len() as u64 {
                return Err("VTEX page exceeds payload length".to_string());
            }
            let slice = &payload[data_offset as usize..end as usize];
            if fnv1a_64(slice) != checksum {
                return Err(format!("VTEX page checksum mismatch for UDIM {udim} mip {mip}"));
            }
            pages.push(VTexPageEntry {
                udim,
                mip,
                page_x,
                page_y,
                pixel_w,
                pixel_h,
                data_offset,
                data_size,
                checksum,
            });
        }

        Ok(Self {
            desc: UdimVirtualTextureDesc {
                name,
                format,
                tile_width,
                tile_height,
                mip_levels,
                page_size,
                border_px,
                udims,
                pages,
            },
            payload,
        })
    }
}

// ---- `.apak` ChaCha20-Poly1305 Authenticated Encryption & Precompiled Shader Cache ----

/// Authenticated ChaCha20-Poly1305 AEAD wrapper for per-title `.apak` v2 encryption.
///
/// Key material is held in `Zeroizing<[u8; 32]>` and wiped on drop; `Debug` is redacted.
#[derive(Clone)]
pub struct ApakCrypto {
    key: Zeroizing<[u8; 32]>,
}

impl std::fmt::Debug for ApakCrypto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ApakCrypto").field(&"[REDACTED]").finish()
    }
}

impl ApakCrypto {
    pub fn new(title_key: &[u8; 32]) -> Self {
        Self {
            key: Zeroizing::new(*title_key),
        }
    }

    /// Generate a fresh 96-bit nonce from the OS CSPRNG (`getrandom`).
    pub fn generate_nonce() -> [u8; 12] {
        let nonce = Nonce::generate();
        let mut out = [0u8; 12];
        out.copy_from_slice(nonce.as_slice());
        out
    }

    /// Encrypt and authenticate `plaintext` with associated `aad` using a fresh OS-CSPRNG nonce.
    pub fn seal(&self, aad: &[u8], plaintext: &[u8]) -> Result<([u8; 12], Vec<u8>), String> {
        let nonce = Self::generate_nonce();
        let ct = self.seal_with_nonce(&nonce, aad, plaintext)?;
        Ok((nonce, ct))
    }

    /// Encrypt and authenticate `plaintext` with caller-supplied 96-bit `nonce` and `aad`.
    pub fn seal_with_nonce(
        &self,
        nonce: &[u8; 12],
        aad: &[u8],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, String> {
        let key = Key::from(*self.key);
        let cipher = ChaCha20Poly1305::new(&key);
        let nonce_val = Nonce::from(*nonce);
        cipher
            .encrypt(
                &nonce_val,
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| "APAK AEAD encryption failed".to_string())
    }

    /// Decrypt and verify Poly1305 tag against `aad` and `nonce`.
    pub fn open(
        &self,
        nonce: &[u8; 12],
        aad: &[u8],
        ciphertext: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, String> {
        let key = Key::from(*self.key);
        let cipher = ChaCha20Poly1305::new(&key);
        let nonce_val = Nonce::from(*nonce);
        let plain = cipher
            .decrypt(
                &nonce_val,
                Payload {
                    msg: ciphertext,
                    aad,
                },
            )
            .map_err(|_| {
                "APAK AEAD authentication failed (wrong title key or tampered archive)".to_string()
            })?;
        Ok(Zeroizing::new(plain))
    }
}

/// Target shader bytecode format stored inside a [`PrecompiledShaderBundle`].
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShaderBytecodeKind {
    Wgsl = 0,
    SpirV = 1,
    Dxil = 2,
}

impl ShaderBytecodeKind {
    pub fn from_u8(v: u8) -> Result<Self, String> {
        match v {
            0 => Ok(Self::Wgsl),
            1 => Ok(Self::SpirV),
            2 => Ok(Self::Dxil),
            _ => Err(format!("Unsupported ShaderBytecodeKind {v}")),
        }
    }
}

/// Single precompiled shader artifact stored inside a [`PrecompiledShaderBundle`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrecompiledShaderEntry {
    pub name: String,
    pub kind: ShaderBytecodeKind,
    pub entry_point: String,
    pub target_profile: String,
    pub source_hash: u64,
    pub bytecode: Vec<u8>,
}

/// Deterministic `SHDR` v1 binary collection of precompiled WGSL / SPIR-V / DXIL shaders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrecompiledShaderBundle {
    pub entries: Vec<PrecompiledShaderEntry>,
}

impl PrecompiledShaderBundle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_wgsl(&mut self, name: &str, entry_point: &str, wgsl: &str) {
        let bytes = wgsl.as_bytes().to_vec();
        let source_hash = fnv1a_64(&bytes);
        self.entries.push(PrecompiledShaderEntry {
            name: name.to_string(),
            kind: ShaderBytecodeKind::Wgsl,
            entry_point: entry_point.to_string(),
            target_profile: "wgsl".to_string(),
            source_hash,
            bytecode: bytes,
        });
    }

    pub fn add_spirv(&mut self, name: &str, entry_point: &str, words: &[u32]) -> Result<(), String> {
        if words.first().copied() != Some(0x0723_0203) {
            return Err(format!(
                "Invalid SPIR-V magic word for shader '{name}' (expected 0x07230203)"
            ));
        }
        let mut bytes = Vec::with_capacity(words.len() * 4);
        for &w in words {
            bytes.extend_from_slice(&w.to_le_bytes());
        }
        let source_hash = fnv1a_64(&bytes);
        self.entries.push(PrecompiledShaderEntry {
            name: name.to_string(),
            kind: ShaderBytecodeKind::SpirV,
            entry_point: entry_point.to_string(),
            target_profile: "spirv1.3".to_string(),
            source_hash,
            bytecode: bytes,
        });
        Ok(())
    }

    pub fn add_dxil(
        &mut self,
        name: &str,
        entry_point: &str,
        profile: &str,
        dxil: &[u8],
    ) -> Result<(), String> {
        if dxil.len() < 8 || &dxil[0..4] != b"DXBC" {
            return Err(format!(
                "Invalid DXIL container for shader '{name}' (missing DXBC header)"
            ));
        }
        let source_hash = fnv1a_64(dxil);
        self.entries.push(PrecompiledShaderEntry {
            name: name.to_string(),
            kind: ShaderBytecodeKind::Dxil,
            entry_point: entry_point.to_string(),
            target_profile: profile.to_string(),
            source_hash,
            bytecode: dxil.to_vec(),
        });
        Ok(())
    }

    /// Pack all compiled shader targets (`wgsl`, `spirv`, `dxil`) from a [`crate::mat_graph::CompiledMaterial`].
    pub fn add_compiled_material(
        &mut self,
        mat: &crate::mat_graph::CompiledMaterial,
    ) -> Result<(), String> {
        self.add_wgsl(&mat.name, "fs_main", &mat.wgsl);
        if let Some(words) = &mat.spirv {
            self.add_spirv(&mat.name, "fs_main", words)?;
        }
        if let Some(dxil) = &mat.dxil {
            self.add_dxil(&mat.name, "fs_main", "ps_6_0", dxil)?;
        }
        Ok(())
    }

    pub fn get(&self, name: &str, kind: ShaderBytecodeKind) -> Option<&PrecompiledShaderEntry> {
        self.entries
            .iter()
            .find(|e| e.name == name && e.kind == kind)
    }

    pub fn spirv_words(entry: &PrecompiledShaderEntry) -> Result<Vec<u32>, String> {
        if entry.kind != ShaderBytecodeKind::SpirV {
            return Err("Shader entry is not SPIR-V".to_string());
        }
        if !entry.bytecode.len().is_multiple_of(4) || entry.bytecode.len() < 4 {
            return Err("Invalid SPIR-V byte length".to_string());
        }
        let words: Vec<u32> = entry
            .bytecode
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        if words.first().copied() != Some(0x0723_0203) {
            return Err("Corrupted SPIR-V magic word".to_string());
        }
        Ok(words)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.entries.len() * 128);
        out.extend_from_slice(SHDR_MAGIC);
        out.extend_from_slice(&SHDR_VERSION.to_le_bytes());
        out.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        for e in &self.entries {
            let name_b = e.name.as_bytes();
            let ep_b = e.entry_point.as_bytes();
            let prof_b = e.target_profile.as_bytes();
            out.extend_from_slice(&(name_b.len() as u32).to_le_bytes());
            out.extend_from_slice(name_b);
            out.push(e.kind as u8);
            out.extend_from_slice(&(ep_b.len() as u32).to_le_bytes());
            out.extend_from_slice(ep_b);
            out.extend_from_slice(&(prof_b.len() as u32).to_le_bytes());
            out.extend_from_slice(prof_b);
            out.extend_from_slice(&e.source_hash.to_le_bytes());
            out.extend_from_slice(&(e.bytecode.len() as u32).to_le_bytes());
            out.extend_from_slice(&e.bytecode);
            let entry_checksum = fnv1a_64(&e.bytecode);
            out.extend_from_slice(&entry_checksum.to_le_bytes());
        }
        let bundle_checksum = fnv1a_64(&out);
        out.extend_from_slice(&bundle_checksum.to_le_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 20 {
            return Err("SHDR shader bundle truncated".to_string());
        }
        if &bytes[0..4] != SHDR_MAGIC {
            return Err("Invalid SHDR magic".to_string());
        }
        let expected_bundle_checksum = u64::from_le_bytes(
            bytes[bytes.len() - 8..]
                .try_into()
                .map_err(|_| "SHDR bundle checksum slice".to_string())?,
        );
        let body = &bytes[..bytes.len() - 8];
        if fnv1a_64(body) != expected_bundle_checksum {
            return Err("SHDR bundle checksum mismatch".to_string());
        }

        let read_u32 = |buf: &[u8], cur: &mut usize| -> Result<u32, String> {
            if *cur + 4 > buf.len() {
                return Err("Truncated SHDR u32 field".to_string());
            }
            let v = u32::from_le_bytes(buf[*cur..*cur + 4].try_into().unwrap());
            *cur += 4;
            Ok(v)
        };
        let read_u64 = |buf: &[u8], cur: &mut usize| -> Result<u64, String> {
            if *cur + 8 > buf.len() {
                return Err("Truncated SHDR u64 field".to_string());
            }
            let v = u64::from_le_bytes(buf[*cur..*cur + 8].try_into().unwrap());
            *cur += 8;
            Ok(v)
        };
        let read_str = |buf: &[u8], cur: &mut usize| -> Result<String, String> {
            let len = read_u32(buf, cur)? as usize;
            if *cur + len > buf.len() {
                return Err("Truncated SHDR string".to_string());
            }
            let s = std::str::from_utf8(&buf[*cur..*cur + len])
                .map_err(|e| format!("Invalid UTF-8 in SHDR bundle: {e}"))?
                .to_string();
            *cur += len;
            Ok(s)
        };

        let mut c = 4usize;
        let version = read_u32(body, &mut c)?;
        if version != SHDR_VERSION {
            return Err(format!("Unsupported SHDR version {version}"));
        }
        let count = read_u32(body, &mut c)? as usize;
        let mut entries = Vec::with_capacity(count.min(4096));
        for _ in 0..count {
            let name = read_str(body, &mut c)?;
            if c >= body.len() {
                return Err("Truncated SHDR entry kind".to_string());
            }
            let kind = ShaderBytecodeKind::from_u8(body[c])?;
            c += 1;
            let entry_point = read_str(body, &mut c)?;
            let target_profile = read_str(body, &mut c)?;
            let source_hash = read_u64(body, &mut c)?;
            let bytecode_len = read_u32(body, &mut c)? as usize;
            if c + bytecode_len + 8 > body.len() {
                return Err("Truncated SHDR bytecode payload".to_string());
            }
            let bytecode = body[c..c + bytecode_len].to_vec();
            c += bytecode_len;
            let entry_checksum = read_u64(body, &mut c)?;
            if fnv1a_64(&bytecode) != entry_checksum {
                return Err(format!("SHDR entry '{name}' checksum mismatch"));
            }
            entries.push(PrecompiledShaderEntry {
                name,
                kind,
                entry_point,
                target_profile,
                source_hash,
                bytecode,
            });
        }
        if c != body.len() {
            return Err("Trailing bytes inside SHDR bundle".to_string());
        }
        Ok(Self { entries })
    }
}

// ---- `.apak` Binary Asset Bundle Cooker & Zero-Copy Reader ----

struct ApakPendingEntry {
    name: String,
    offset: u64,
    size: u64,
    checksum: u64,
}

/// Builder for `.apak` binary asset bundles (`APAK` v1 unencrypted & v2 ChaCha20-Poly1305 encrypted).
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
        // 16-byte v1 header precedes payload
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

    /// Pack a [`PrecompiledShaderBundle`] under `"shaders/precompiled.bundle"`.
    pub fn add_shader_bundle(&mut self, bundle: &PrecompiledShaderBundle) {
        self.add_shader_bundle_at(DEFAULT_SHADER_BUNDLE_ENTRY, bundle);
    }

    /// Pack a [`PrecompiledShaderBundle`] under a custom entry name.
    pub fn add_shader_bundle_at(&mut self, name: &str, bundle: &PrecompiledShaderBundle) {
        self.add_entry(name, &bundle.encode());
    }

    /// Pack a cooked audio asset under `audio/<name>` (prepending `audio/` if missing).
    pub fn add_audio_entry(&mut self, name: &str, data: &[u8]) {
        let trimmed = name.trim_start_matches('/');
        let entry_name = if trimmed.starts_with("audio/") {
            trimmed.to_string()
        } else {
            format!("audio/{trimmed}")
        };
        self.add_entry(&entry_name, data);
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

    /// Finalize into a ChaCha20-Poly1305 authenticated-encrypted `.apak` v2 archive.
    ///
    /// Both the payload and the entire table of contents (entry names, sizes, offsets, checksums)
    /// are encrypted, and the 32-byte header (magic, version, flags, nonce) is bound as AAD.
    pub fn finish_encrypted(self, title_key: &[u8; 32]) -> Result<Vec<u8>, String> {
        let table_offset = APAK_V2_INNER_HEADER_LEN + self.payload.len() as u64;
        let mut inner = Zeroizing::new(Vec::with_capacity(
            table_offset as usize + self.entries.len() * 48,
        ));
        inner.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());
        inner.extend_from_slice(&table_offset.to_le_bytes());
        inner.extend_from_slice(&self.payload);

        for e in &self.entries {
            let nb = e.name.as_bytes();
            let inner_offset = (e.offset - 16) + APAK_V2_INNER_HEADER_LEN;
            inner.extend_from_slice(&(nb.len() as u32).to_le_bytes());
            inner.extend_from_slice(nb);
            inner.extend_from_slice(&inner_offset.to_le_bytes());
            inner.extend_from_slice(&e.size.to_le_bytes());
            inner.extend_from_slice(&e.checksum.to_le_bytes());
        }

        let nonce = ApakCrypto::generate_nonce();
        let mut header = [0u8; APAK_V2_HEADER_LEN];
        header[0..4].copy_from_slice(APAK_MAGIC);
        header[4..8].copy_from_slice(&APAK_ENCRYPTED_VERSION.to_le_bytes());
        header[8..12].copy_from_slice(&APAK_FLAG_ENCRYPTED.to_le_bytes());
        header[12..16].copy_from_slice(&0u32.to_le_bytes());
        header[16..28].copy_from_slice(&nonce);
        header[28..32].copy_from_slice(&0u32.to_le_bytes());

        let crypto = ApakCrypto::new(title_key);
        let ciphertext = crypto.seal_with_nonce(&nonce, &header, &inner)?;
        let mut out = Vec::with_capacity(APAK_V2_HEADER_LEN + ciphertext.len());
        out.extend_from_slice(&header);
        out.extend_from_slice(&ciphertext);
        Ok(out)
    }

    /// Encrypt with `title_key` and write an `.apak` v2 bundle to `path`.
    pub fn write_encrypted(self, path: &Path, title_key: &[u8; 32]) -> Result<(), String> {
        let bytes = self.finish_encrypted(title_key)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating parent dir '{}': {e}", parent.display()))?;
        }
        std::fs::write(path, bytes)
            .map_err(|e| format!("Failed writing encrypted APAK '{}': {e}", path.display()))
    }
}

#[derive(Clone, Copy, Debug)]
struct ApakTocEntry {
    offset: usize,
    size: usize,
    checksum: u64,
}

enum ApakBacking<'a> {
    Borrowed(&'a [u8]),
    Owned(Zeroizing<Vec<u8>>),
}

impl ApakBacking<'_> {
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Borrowed(b) => b,
            Self::Owned(v) => v.as_slice(),
        }
    }
}

/// Zero-copy (v1) and authenticated-decrypted (v2) reader for `.apak` binary asset bundles.
pub struct ApakReader<'a> {
    backing: ApakBacking<'a>,
    toc: HashMap<Cow<'a, str>, ApakTocEntry>,
    encrypted: bool,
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
        if version == APAK_ENCRYPTED_VERSION {
            return Err(
                "APAK v2 archive is encrypted; use ApakReader::open_encrypted".to_string(),
            );
        }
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
                Cow::Borrowed(name),
                ApakTocEntry {
                    offset,
                    size,
                    checksum,
                },
            );
        }
        Ok(Self {
            backing: ApakBacking::Borrowed(bytes),
            toc,
            encrypted: false,
        })
    }

    /// Open and authenticate an encrypted `.apak` v2 archive using `title_key`.
    pub fn open_encrypted(bytes: &'a [u8], title_key: &[u8; 32]) -> Result<Self, String> {
        if bytes.len() < APAK_V2_HEADER_LEN + 16 {
            return Err("Encrypted APAK buffer shorter than 32-byte header + AEAD tag".to_string());
        }
        if &bytes[0..4] != APAK_MAGIC {
            return Err("Invalid APAK magic".to_string());
        }
        let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if version != APAK_ENCRYPTED_VERSION {
            return Err(format!(
                "Expected encrypted APAK v2 archive, got version {version}"
            ));
        }
        let flags = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        let reserved = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
        let aad_reserved = u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);
        if (flags & APAK_FLAG_ENCRYPTED) == 0 || (flags & !APAK_FLAG_ENCRYPTED) != 0 {
            return Err(format!("Unsupported encrypted APAK flags {flags:#x}"));
        }
        if reserved != 0 || aad_reserved != 0 {
            return Err("Non-zero reserved header fields in encrypted APAK v2".to_string());
        }
        let mut nonce = [0u8; 12];
        nonce.copy_from_slice(&bytes[16..28]);
        let aad = &bytes[0..APAK_V2_HEADER_LEN];
        let ciphertext = &bytes[APAK_V2_HEADER_LEN..];

        let crypto = ApakCrypto::new(title_key);
        let plain = crypto.open(&nonce, aad, ciphertext)?;
        if plain.len() < APAK_V2_INNER_HEADER_LEN as usize {
            return Err("Decrypted APAK v2 payload truncated".to_string());
        }
        let entry_count = u32::from_le_bytes([plain[0], plain[1], plain[2], plain[3]]) as usize;
        let table_offset_u64 = u64::from_le_bytes(
            plain[4..12]
                .try_into()
                .map_err(|_| "APAK v2 table_offset slice".to_string())?,
        );
        let table_offset = usize::try_from(table_offset_u64)
            .map_err(|_| "APAK v2 table_offset exceeds address space".to_string())?;
        if table_offset < APAK_V2_INNER_HEADER_LEN as usize || table_offset > plain.len() {
            return Err("Encrypted APAK v2 table offset out of bounds".to_string());
        }

        let mut cursor = table_offset;
        let mut toc = HashMap::with_capacity(entry_count.min(65_536));
        for _ in 0..entry_count {
            if cursor + 4 > plain.len() {
                return Err("Truncated encrypted APAK entry name length".to_string());
            }
            let name_len = u32::from_le_bytes([
                plain[cursor],
                plain[cursor + 1],
                plain[cursor + 2],
                plain[cursor + 3],
            ]) as usize;
            cursor += 4;
            if cursor + name_len + 24 > plain.len() {
                return Err("Truncated encrypted APAK TOC entry".to_string());
            }
            let name = std::str::from_utf8(&plain[cursor..cursor + name_len])
                .map_err(|e| format!("Invalid UTF-8 encrypted APAK entry name: {e}"))?
                .to_string();
            cursor += name_len;
            let offset_u64 = u64::from_le_bytes(
                plain[cursor..cursor + 8]
                    .try_into()
                    .map_err(|_| "APAK offset slice".to_string())?,
            );
            cursor += 8;
            let size_u64 = u64::from_le_bytes(
                plain[cursor..cursor + 8]
                    .try_into()
                    .map_err(|_| "APAK size slice".to_string())?,
            );
            cursor += 8;
            let checksum = u64::from_le_bytes(
                plain[cursor..cursor + 8]
                    .try_into()
                    .map_err(|_| "APAK checksum slice".to_string())?,
            );
            cursor += 8;
            let offset = usize::try_from(offset_u64)
                .map_err(|_| "APAK entry offset exceeds usize".to_string())?;
            let size = usize::try_from(size_u64)
                .map_err(|_| "APAK entry size exceeds usize".to_string())?;
            if offset < APAK_V2_INNER_HEADER_LEN as usize
                || offset.saturating_add(size) > table_offset
            {
                return Err(format!("Encrypted APAK entry '{name}' exceeds payload bounds"));
            }
            toc.insert(
                Cow::Owned(name),
                ApakTocEntry {
                    offset,
                    size,
                    checksum,
                },
            );
        }
        Ok(Self {
            backing: ApakBacking::Owned(plain),
            toc,
            encrypted: true,
        })
    }

    pub fn is_encrypted(&self) -> bool {
        self.encrypted
    }

    pub fn len(&self) -> usize {
        self.toc.len()
    }

    pub fn is_empty(&self) -> bool {
        self.toc.is_empty()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.toc.keys().map(|k| k.as_ref())
    }

    /// Lookup `name` with FNV-1a integrity verification (zero-copy for v1, decrypted slice for v2).
    pub fn get(&self, name: &str) -> Result<Option<&[u8]>, String> {
        let Some(entry) = self.toc.get(name) else {
            return Ok(None);
        };
        let bytes = self.backing.as_slice();
        let slice = &bytes[entry.offset..entry.offset + entry.size];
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
        for name in self.toc.keys() {
            let _ = self.get(name.as_ref())?;
        }
        Ok(())
    }

    /// Read and decode the default [`PrecompiledShaderBundle`] if present in this archive.
    pub fn read_shader_bundle(&self) -> Result<Option<PrecompiledShaderBundle>, String> {
        self.read_shader_bundle_at(DEFAULT_SHADER_BUNDLE_ENTRY)
    }

    /// Read and decode a [`PrecompiledShaderBundle`] from a custom entry name.
    pub fn read_shader_bundle_at(
        &self,
        name: &str,
    ) -> Result<Option<PrecompiledShaderBundle>, String> {
        let Some(bytes) = self.get(name)? else {
            return Ok(None);
        };
        PrecompiledShaderBundle::decode(bytes).map(Some)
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

    #[test]
    fn bc6h_hdr_encode_decode_preserves_hdr_highlights() {
        let w = 8u32;
        let h = 8u32;
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        let mut rgba16 = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let (r, g, b) = if x >= 4 && y >= 4 {
                    (
                        180.0f32 - (x - 4) as f32 * 4.0,
                        120.0f32 - (y - 4) as f32 * 3.0,
                        40.0f32 + (x - 4) as f32 * 2.0,
                    )
                } else {
                    let t = (x + y) as f32;
                    (0.05 + t * 0.45, 0.03 + t * 0.32, 0.08 + t * 0.18)
                };
                rgb.extend_from_slice(&[r, g, b]);
                rgba16.extend_from_slice(&[
                    f16::from_f32(r).to_bits(),
                    f16::from_f32(g).to_bits(),
                    f16::from_f32(b).to_bits(),
                    f16::ONE.to_bits(),
                ]);
            }
        }
        let bc6h = compress_rgb_f32_to_bc6h_ufloat(w, h, &rgb);
        assert_eq!(bc6h.len(), 4 * 16);
        let bc6h_f16 = compress_rgba_f16_to_bc6h_ufloat(w, h, &rgba16);
        assert_eq!(bc6h_f16.len(), 4 * 16);

        let decoded = decode_bc6h_ufloat(w, h, &bc6h);
        assert_eq!(decoded.len(), (w * h * 3) as usize);
        let mut peak = 0.0f32;
        let mut rel_sq_sum = 0.0f64;
        for (src, dst) in rgb.as_chunks::<3>().0.iter().zip(decoded.as_chunks::<3>().0.iter()) {
            for c in 0..3 {
                assert!(dst[c].is_finite() && dst[c] >= 0.0);
                peak = peak.max(dst[c]);
                let rel = (f64::from(dst[c]) - f64::from(src[c])) / f64::from(src[c]).max(0.25);
                rel_sq_sum += rel * rel;
            }
        }
        let rel_rmse = (rel_sq_sum / f64::from(w * h * 3)).sqrt();
        assert!(peak > 120.0, "BC6H UF16 must preserve HDR peak > 120.0, got {peak}");
        assert!(rel_rmse < 0.15, "BC6H UF16 relative RMSE too high: {rel_rmse}");
    }

    fn run_bc6h_gpu_sampling(backends: wgpu::Backends, label: &str) {
        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(backends));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("bc6h-gpu-test"),
            required_features: adapter.features() & wgpu::Features::TEXTURE_COMPRESSION_BC,
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        }))
        .expect("device");
        assert!(
            device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
            "{label}: RTX 5060 Ti must support TEXTURE_COMPRESSION_BC"
        );

        let w = 8u32;
        let h = 8u32;
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                let is_hot = x < 4 && y < 4;
                let pixel = if is_hot {
                    [210.0f32, 130.0, 45.0]
                } else {
                    [0.2 + x as f32 * 0.25, 0.15 + y as f32 * 0.2, 0.3]
                };
                rgb.extend_from_slice(&pixel);
            }
        }
        let (tex, fmt) = upload_bc6h_texture_or_fallback(&device, &queue, w, h, &rgb);
        assert_eq!(
            fmt,
            wgpu::TextureFormat::Bc6hRgbUfloat,
            "{label}: must use native Bc6hRgbUfloat"
        );

        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bc6h-sample-test"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
@group(0) @binding(0) var t_hdr: texture_2d<f32>;
@group(0) @binding(1) var s_hdr: sampler;

@vertex fn vs_main(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vid << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vid & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / vec2<f32>(8.0, 8.0);
    return textureSampleLevel(t_hdr, s_hdr, uv, 0.0);
}
"#
                .into(),
            ),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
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
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipe = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let out_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let out_view = out_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let rb = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256 * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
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
            wgpu::TexelCopyTextureInfo {
                texture: &out_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &rb,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));
        let slice = rb.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let mapped = slice.get_mapped_range().unwrap();
        let mut peak_r = 0.0f32;
        let mut hdr_hits = 0usize;
        for y in 0..h as usize {
            let row = &mapped[y * 256..y * 256 + (w as usize * 8)];
            let words: &[u16] = bytemuck::cast_slice(row);
            for px in words.as_chunks::<4>().0 {
                let r = f16::from_bits(px[0]).to_f32();
                peak_r = peak_r.max(r);
                if r > 100.0 {
                    hdr_hits += 1;
                }
            }
        }
        drop(mapped);
        rb.unmap();
        assert!(
            peak_r > 150.0 && hdr_hits >= 16,
            "{label}: GPU Bc6hRgbUfloat sampling must preserve HDR > 150.0 (peak={peak_r}, hdr_hits={hdr_hits})"
        );
    }

    #[test]
    fn gpu_m2_2_bc6h_hdr_dx12_and_vulkan() {
        run_bc6h_gpu_sampling(wgpu::Backends::DX12, "DX12");
        run_bc6h_gpu_sampling(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_bc6h_modes_11_to_14_parity(backends: wgpu::Backends, label: &str) {
        let instance = wgpu::Instance::new(crate::preferred_instance_descriptor(backends));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("bc6h-modes-parity-test"),
            required_features: adapter.features() & wgpu::Features::TEXTURE_COMPRESSION_BC,
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        }))
        .expect("device");
        assert!(
            device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
            "{label}: RTX 5060 Ti must support TEXTURE_COMPRESSION_BC"
        );

        let w = 16u32;
        let h = 4u32;
        let mut rgb = vec![0.0f32; (w * h * 3) as usize];
        for y in 0..h {
            for x in 0..w {
                let bx = x / 4;
                let lx = x % 4;
                let px = match bx {
                    // Block 0 -> Mode 11 (0b00011): large contrast exceeding 9-bit signed delta
                    0 => {
                        if (lx + y) % 2 == 0 {
                            [0.01, 0.0, 100.0]
                        } else {
                            [120.0, 4.0, 0.25]
                        }
                    }
                    // Block 1 -> Mode 12 (0b00111): fits 11.9 delta, exceeds 12.8 delta
                    1 => {
                        if lx < 2 {
                            [2.004, 3.004, 4.004]
                        } else {
                            [4.804, 7.204, 9.604]
                        }
                    }
                    // Block 2 -> Mode 13 (0b01011): fits 12.8 delta, exceeds 16.4 delta
                    2 => {
                        if lx < 2 {
                            [5.0, 6.0, 7.0]
                        } else {
                            [5.4, 6.4, 7.4]
                        }
                    }
                    // Block 3 -> Mode 14 (0b01111): non-12-bit constant fitting 16.4
                    _ => [5.004, 6.008, 7.012],
                };
                let dst = ((y * w + x) as usize) * 3;
                rgb[dst..dst + 3].copy_from_slice(&px);
            }
        }

        let bc6h = compress_rgb_f32_to_bc6h_ufloat(w, h, &rgb);
        assert_eq!(bc6h.len(), 4 * 16);
        let modes: Vec<u8> = bc6h.as_chunks::<16>().0.iter().map(|b| b[0] & 0x1F).collect();
        assert_eq!(
            modes,
            vec![0b00011, 0b00111, 0b01011, 0b01111],
            "{label}: expected BC6H blocks to exercise Modes 11, 12, 13, and 14; got {modes:?}"
        );
        let cpu_dec = decode_bc6h_ufloat(w, h, &bc6h);

        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bc6h-modes-tex"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bc6hRgbUfloat,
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
            &bc6h,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * 16),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bc6h-load-parity"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
@group(0) @binding(0) var t_hdr: texture_2d<f32>;

@vertex fn vs_main(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vid << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vid & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(t_hdr, vec2<i32>(i32(pos.x), i32(pos.y)), 0);
}
"#
                .into(),
            ),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipe = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let out_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let out_view = out_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let rb = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256 * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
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
            wgpu::TexelCopyTextureInfo {
                texture: &out_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &rb,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));
        let slice = rb.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let mapped = slice.get_mapped_range().unwrap();

        let mut max_rel_diff = 0.0f32;
        for y in 0..h as usize {
            let row = &mapped[y * 256..y * 256 + (w as usize * 8)];
            let words: &[u16] = bytemuck::cast_slice(row);
            for x in 0..w as usize {
                let gpu_px = [
                    f16::from_bits(words[x * 4]).to_f32(),
                    f16::from_bits(words[x * 4 + 1]).to_f32(),
                    f16::from_bits(words[x * 4 + 2]).to_f32(),
                ];
                let idx = (y * w as usize + x) * 3;
                let cpu_px = [cpu_dec[idx], cpu_dec[idx + 1], cpu_dec[idx + 2]];
                for c in 0..3 {
                    let denom = cpu_px[c].abs().max(gpu_px[c].abs()).max(1e-3);
                    let rel = (cpu_px[c] - gpu_px[c]).abs() / denom;
                    max_rel_diff = max_rel_diff.max(rel);
                    assert!(
                        rel < 0.02,
                        "{label}: CPU vs GPU BC6H mismatch at ({x},{y}) ch={c} mode={:#07b}: cpu={} gpu={} rel={}",
                        modes[x / 4],
                        cpu_px[c],
                        gpu_px[c],
                        rel
                    );
                }
            }
        }
        drop(mapped);
        rb.unmap();
        assert!(
            max_rel_diff < 0.02,
            "{label}: max_rel_diff={max_rel_diff} >= 0.02"
        );
    }

    #[test]
    fn gpu_m2_2_bc6h_modes_11_to_14_cpu_gpu_parity_dx12_and_vulkan() {
        run_bc6h_modes_11_to_14_parity(wgpu::Backends::DX12, "DX12");
        run_bc6h_modes_11_to_14_parity(wgpu::Backends::VULKAN, "Vulkan");
    }

    #[test]
    fn udim_vtex_apak_roundtrip() {
        let mut tile1 = Vec::with_capacity(64 * 64 * 4);
        let mut tile2 = Vec::with_capacity(64 * 64 * 4);
        for y in 0..64u32 {
            for x in 0..64u32 {
                tile1.extend_from_slice(&[220, ((x * 3) & 0xFF) as u8, 30, 255]);
                tile2.extend_from_slice(&[25, 200, ((y * 3) & 0xFF) as u8, 255]);
            }
        }
        let cooked = cook_udim_tiles_rgba8(
            "hero_skin",
            &[(1001, 64, 64, &tile1), (1002, 64, 64, &tile2)],
            VTexCookFormat::Bc7RgbaUnormSrgb,
            VTexTileConfig {
                page_size: 32,
                border_px: 4,
            },
            3,
        )
        .expect("cook UDIM");
        assert_eq!(cooked.desc.udims.len(), 2);
        assert!(cooked.desc.pages.len() >= 8);

        let mut writer = ApakWriter::new();
        // Legacy entry proves backwards-compatible v1 container coexistence.
        writer.add_entry("legacy/meta.bin", b"V1_COMPAT_PAYLOAD");
        cooked.pack_into_apak(&mut writer, "vtex/hero_skin");
        let bytes = writer.finish();

        let reader = ApakReader::open(&bytes).expect("open apak");
        reader.verify_all().expect("verify checksums");
        assert_eq!(
            reader.get("legacy/meta.bin").unwrap(),
            Some(b"V1_COMPAT_PAYLOAD".as_slice())
        );
        let loaded = CookedUdimVirtualTexture::load_from_apak(&reader, "vtex/hero_skin")
            .expect("load cooked UDIM");
        assert_eq!(loaded, cooked);
    }

    #[test]
    fn apak_v2_encrypted_roundtrip_tamper_wrong_key_and_zero_leakage() {
        let title_key: [u8; 32] = [
            0x41, 0x65, 0x74, 0x68, 0x65, 0x72, 0x5f, 0x54, 0x69, 0x74, 0x6c, 0x65, 0x5f, 0x4b,
            0x65, 0x79, 0x10, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc,
            0xdd, 0xee, 0xff, 0x01,
        ];
        let wrong_key = [0x99u8; 32];

        let mut writer = ApakWriter::new();
        let secret_name = "characters/hero_confidential_rig.mesh";
        let secret_payload = b"SECRET_PROPRIETARY_GAME_ASSET_DATA_DO_NOT_LEAK";
        writer.add_entry(secret_name, secret_payload);
        writer.add_entry("config/manifest.json", b"{\"title\":\"Starlight\"}");

        let scratch_dir = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("aether_apak_test");
        let pak_path = scratch_dir.join("game_title.apak");
        writer
            .write_encrypted(&pak_path, &title_key)
            .expect("write_encrypted");
        let enc_bytes_a = std::fs::read(&pak_path).expect("read encrypted apak");
        let _ = std::fs::remove_file(&pak_path);
        let _ = std::fs::remove_dir(&scratch_dir);

        // Second write with identical inputs must use a fresh CSPRNG 96-bit nonce.
        let mut writer2 = ApakWriter::new();
        writer2.add_entry(secret_name, secret_payload);
        writer2.add_entry("config/manifest.json", b"{\"title\":\"Starlight\"}");
        let enc_bytes_b = writer2.finish_encrypted(&title_key).expect("finish_encrypted 2");
        assert_ne!(&enc_bytes_a[16..28], &enc_bytes_b[16..28], "nonce must be unique");
        assert_ne!(enc_bytes_a, enc_bytes_b, "ciphertext must differ across nonces");

        // Zero plaintext leakage of entry names, payloads, or key bytes.
        assert!(
            !enc_bytes_a
                .windows(secret_name.len())
                .any(|w| w == secret_name.as_bytes()),
            "entry name leaked in plaintext"
        );
        assert!(
            !enc_bytes_a
                .windows(secret_payload.len())
                .any(|w| w == secret_payload),
            "entry payload leaked in plaintext"
        );
        assert!(
            !enc_bytes_a.windows(16).any(|w| w == &title_key[..16]),
            "key material leaked in archive"
        );

        // Reject unencrypted open() on v2, and reject open_encrypted() on v1.
        assert!(ApakReader::open(&enc_bytes_a).is_err());
        let mut v1w = ApakWriter::new();
        v1w.add_entry("a.bin", b"hello");
        let v1_bytes = v1w.finish();
        assert!(ApakReader::open_encrypted(&v1_bytes, &title_key).is_err());

        // Reject wrong key.
        assert!(ApakReader::open_encrypted(&enc_bytes_a, &wrong_key).is_err());

        // Reject header AAD tamper (flip reserved byte at offset 12).
        let mut tampered_aad = enc_bytes_a.clone();
        tampered_aad[12] ^= 0x01;
        assert!(ApakReader::open_encrypted(&tampered_aad, &title_key).is_err());

        // Reject ciphertext / Poly1305 tag tamper.
        let mut tampered_ct = enc_bytes_a.clone();
        let last = tampered_ct.len() - 1;
        tampered_ct[last] ^= 0x80;
        assert!(ApakReader::open_encrypted(&tampered_ct, &title_key).is_err());

        // Valid open_encrypted round-trip.
        let reader = ApakReader::open_encrypted(&enc_bytes_a, &title_key).expect("open_encrypted");
        assert!(reader.is_encrypted());
        assert_eq!(reader.len(), 2);
        reader.verify_all().expect("verify_all v2");
        assert_eq!(
            reader.get(secret_name).unwrap(),
            Some(secret_payload.as_slice())
        );
        assert_eq!(
            reader.get("config/manifest.json").unwrap(),
            Some(b"{\"title\":\"Starlight\"}".as_slice())
        );
        // Redacted Debug check for ApakCrypto.
        let crypto = ApakCrypto::new(&title_key);
        let dbg = format!("{crypto:?}");
        assert!(dbg.contains("REDACTED"));
        assert!(!dbg.contains("0x41") && !dbg.contains("65,"));
    }

    #[test]
    fn apak_v2_encrypted_udim_vtex_and_precompiled_shader_bundle_roundtrip() {
        use crate::mat_graph::{
            compile_material_graph, MaterialCompileTarget, MaterialEdge, MaterialGraph,
            MaterialNode, MaterialNodeKind, MaterialShadingModel,
        };

        let title_key = [0x5Au8; 32];

        // 1. Cook UDIM virtual texture
        let mut tile = Vec::with_capacity(64 * 64 * 4);
        for y in 0..64u32 {
            for x in 0..64u32 {
                tile.extend_from_slice(&[((x * 4) & 0xFF) as u8, ((y * 4) & 0xFF) as u8, 180, 255]);
            }
        }
        let cooked_vtex = cook_udim_tiles_rgba8(
            "encrypted_albedo",
            &[(1001, 64, 64, &tile)],
            VTexCookFormat::Bc7RgbaUnormSrgb,
            VTexTileConfig {
                page_size: 32,
                border_px: 4,
            },
            2,
        )
        .expect("cook UDIM");

        // 2. Compile real material graph to WGSL + SPIR-V (+ DXIL when dxc.exe is present)
        let graph = MaterialGraph {
            name: "encrypted_pbr_shader".into(),
            shading_model: MaterialShadingModel::StandardPbr,
            nodes: vec![
                MaterialNode {
                    id: 1,
                    kind: MaterialNodeKind::ConstVec3([0.8, 0.25, 0.15]),
                },
                MaterialNode {
                    id: 2,
                    kind: MaterialNodeKind::ConstFloat(0.35),
                },
                MaterialNode {
                    id: 3,
                    kind: MaterialNodeKind::ConstFloat(0.1),
                },
                MaterialNode {
                    id: 10,
                    kind: MaterialNodeKind::MaterialOutput {
                        shading_model: MaterialShadingModel::StandardPbr,
                    },
                },
            ],
            edges: vec![
                MaterialEdge {
                    from_node: 1,
                    from_pin: "value".into(),
                    to_node: 10,
                    to_pin: "base_color".into(),
                },
                MaterialEdge {
                    from_node: 2,
                    from_pin: "value".into(),
                    to_node: 10,
                    to_pin: "roughness".into(),
                },
                MaterialEdge {
                    from_node: 3,
                    from_pin: "value".into(),
                    to_node: 10,
                    to_pin: "metallic".into(),
                },
            ],
            double_sided: false,
            alpha_blend: false,
        };
        let mut targets = vec![MaterialCompileTarget::Wgsl, MaterialCompileTarget::SpirV];
        let has_dxc = crate::mat_graph::find_windows_dxc_exe().is_some();
        if has_dxc {
            targets.push(MaterialCompileTarget::Dxil);
        }
        let compiled = compile_material_graph(&graph, &targets).expect("compile_material_graph");
        assert!(compiled.spirv.is_some());
        if has_dxc {
            assert!(compiled.dxil.is_some());
        }

        let mut bundle = PrecompiledShaderBundle::new();
        bundle
            .add_compiled_material(&compiled)
            .expect("pack compiled material into shader bundle");

        // 3. Verify unencrypted v1 round-trip of shader bundle
        let mut v1_writer = ApakWriter::new();
        v1_writer.add_shader_bundle(&bundle);
        let v1_bytes = v1_writer.finish();
        let v1_reader = ApakReader::open(&v1_bytes).expect("open v1");
        assert!(!v1_reader.is_encrypted());
        let decoded_v1 = v1_reader
            .read_shader_bundle()
            .expect("read shader bundle v1")
            .expect("bundle present v1");
        assert_eq!(decoded_v1, bundle);

        // 4. Verify encrypted v2 round-trip of UDIM VTex + PrecompiledShaderBundle
        let mut v2_writer = ApakWriter::new();
        cooked_vtex.pack_into_apak(&mut v2_writer, "vtex/encrypted_albedo");
        v2_writer.add_shader_bundle(&bundle);
        let v2_bytes = v2_writer
            .finish_encrypted(&title_key)
            .expect("finish_encrypted v2");

        let v2_reader = ApakReader::open_encrypted(&v2_bytes, &title_key).expect("open_encrypted");
        v2_reader.verify_all().expect("verify_all v2");
        let loaded_vtex =
            CookedUdimVirtualTexture::load_from_apak(&v2_reader, "vtex/encrypted_albedo")
                .expect("load UDIM from encrypted apak");
        assert_eq!(loaded_vtex, cooked_vtex);

        let decoded_v2 = v2_reader
            .read_shader_bundle()
            .expect("read shader bundle v2")
            .expect("bundle present v2");
        assert_eq!(decoded_v2, bundle);
        assert!(decoded_v2
            .get("encrypted_pbr_shader", ShaderBytecodeKind::Wgsl)
            .is_some());
        let spv_entry = decoded_v2
            .get("encrypted_pbr_shader", ShaderBytecodeKind::SpirV)
            .expect("SPIR-V entry");
        let words = PrecompiledShaderBundle::spirv_words(spv_entry).expect("spirv_words");
        assert_eq!(words.first().copied(), Some(0x0723_0203));
        if has_dxc {
            let dxil_entry = decoded_v2
                .get("encrypted_pbr_shader", ShaderBytecodeKind::Dxil)
                .expect("DXIL entry");
            assert_eq!(&dxil_entry.bytecode[0..4], b"DXBC");
        }
    }
}

// ============================================================================
// Audio Cooking & EBU R128 (-20 LUFS / -1.5 dBTP) Normalization for `.apak`
// ============================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct CookedAudioAsset {
    pub entry_name: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub frame_count: usize,
    pub duration_secs: f32,
    pub lufs_estimated: f32,
    pub peak_dbfs: f32,
    pub used_ffmpeg: bool,
    pub bytes: Vec<u8>,
}

fn sanitize_audio_stem(raw: &str) -> String {
    let stem = Path::new(raw)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(raw);
    let mut out = String::with_capacity(stem.len());
    for ch in stem.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "audio_clip".to_string()
    } else {
        trimmed.to_string()
    }
}

fn encode_pcm16_wav_generic(samples: &[f32], sample_rate: u32, channels: u16) -> Vec<u8> {
    let ch = channels.max(1);
    let sr = sample_rate.max(8_000);
    let bits_per_sample: u16 = 16;
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36u32.saturating_add(data_bytes);
    let byte_rate = sr * u32::from(ch) * u32::from(bits_per_sample / 8);
    let block_align = ch * (bits_per_sample / 8);

    let mut out = Vec::with_capacity((44 + data_bytes) as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&ch.to_le_bytes());
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let v = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
        let q = (v * 32767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    out
}

fn measure_lufs_and_peak(samples: &[f32], channels: u16) -> (f32, f32) {
    if samples.is_empty() {
        return (-120.0, -120.0);
    }
    let ch = usize::from(channels.max(1));
    let frames = (samples.len() / ch).max(1);
    let mut sum_sq = 0.0f64;
    let mut max_abs = 0.0f32;
    for &s in samples {
        let v = if s.is_finite() { s } else { 0.0 };
        sum_sq += f64::from(v) * f64::from(v);
        max_abs = max_abs.max(v.abs());
    }
    // ITU-R BS.1770 / EBU R128 sums channel mean-square energies (sum_c z_c) across channels.
    let mean_power = sum_sq / frames as f64;
    let lufs = if mean_power > 1e-12 {
        (10.0 * mean_power.log10()) as f32
    } else {
        -120.0
    };
    let peak_dbfs = if max_abs > 1e-6 {
        20.0 * max_abs.log10()
    } else {
        -120.0
    };
    (lufs, peak_dbfs)
}

fn normalize_lufs_pure_rust(
    samples: &[f32],
    channels: u16,
    target_lufs: f32,
    max_tp_db: f32,
) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }
    let (cur_lufs, _) = measure_lufs_and_peak(samples, channels);
    let max_peak = 10.0f32.powf(max_tp_db / 20.0).min(0.999);
    let max_abs = samples
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(0.0f32, |m, v| m.max(v.abs()));

    let gain = if cur_lufs > -70.0 && max_abs > 1e-6 {
        let desired = 10.0f32.powf((target_lufs - cur_lufs) / 20.0);
        let peak_cap = max_peak / max_abs;
        desired.min(peak_cap).clamp(0.01, 100.0)
    } else {
        1.0
    };

    samples
        .iter()
        .map(|&s| {
            if s.is_finite() {
                (s * gain).clamp(-max_peak, max_peak)
            } else {
                0.0
            }
        })
        .collect()
}

fn parse_pcm16_wav_chunks(bytes: &[u8]) -> Option<(u32, u16, Vec<f32>)> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut fmt_info: Option<(u16, u16, u32, u16)> = None;
    let mut data_slice: Option<&[u8]> = None;
    let mut pos = 12usize;
    while pos < bytes.len() {
        if pos + 8 > bytes.len() {
            if fmt_info.is_some() && data_slice.is_some() && bytes.len() - pos == 1 {
                break;
            }
            return None;
        }
        let chunk_id = &bytes[pos..pos + 4];
        let chunk_size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start.checked_add(chunk_size)?;
        if payload_end > bytes.len() {
            return None;
        }
        if chunk_id == b"fmt " {
            if chunk_size < 16 {
                return None;
            }
            let audio_fmt = u16::from_le_bytes([bytes[payload_start], bytes[payload_start + 1]]);
            let ch = u16::from_le_bytes([bytes[payload_start + 2], bytes[payload_start + 3]]);
            let sr = u32::from_le_bytes([
                bytes[payload_start + 4],
                bytes[payload_start + 5],
                bytes[payload_start + 6],
                bytes[payload_start + 7],
            ]);
            let bits = u16::from_le_bytes([bytes[payload_start + 14], bytes[payload_start + 15]]);
            if audio_fmt != 1 || bits != 16 || ch == 0 || sr == 0 {
                return None;
            }
            fmt_info = Some((audio_fmt, ch, sr, bits));
        } else if chunk_id == b"data" {
            data_slice = Some(&bytes[payload_start..payload_end]);
        }
        pos = payload_end.saturating_add(chunk_size & 1);
    }

    let (_, ch, sr, _) = fmt_info?;
    let data = data_slice?;
    let mut pcm = Vec::with_capacity(data.len() / 2);
    for chunk in data.as_chunks::<2>().0 {
        pcm.push(f32::from(i16::from_le_bytes(*chunk)) / 32767.0);
    }
    if pcm.is_empty() || pcm.iter().any(|v| !v.is_finite()) {
        return None;
    }
    Some((sr.max(8_000), ch.max(1), pcm))
}

fn try_ffmpeg_loudnorm_wav(
    raw_bytes: &[u8],
    src_ext: &str,
) -> Option<(Vec<u8>, u32, u16, Vec<f32>)> {
    // `AETHER_COOK_FFMPEG=0` (set by `aether-cook` unless `--ffmpeg`) skips the external process:
    // cooks become independent of what is installed and cache cleanly.
    if std::env::var_os("AETHER_COOK_FFMPEG").is_some_and(|v| v == "0") {
        return None;
    }
    let ext = src_ext.trim().trim_start_matches('.').to_ascii_lowercase();
    if raw_bytes.is_empty() || ext.is_empty() {
        return None;
    }
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("aether_cook_aud_{pid}_{id}"));
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let in_path = dir.join(format!("in.{ext}"));
    let out_path = dir.join("out.wav");

    let cleanup = |d: &Path| {
        let _ = std::fs::remove_dir_all(d);
    };

    if std::fs::write(&in_path, raw_bytes).is_err() {
        cleanup(&dir);
        return None;
    }

    let status = std::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-i",
        ])
        .arg(&in_path)
        .args([
            "-map_metadata",
            "-1",
            "-af",
            "loudnorm=I=-20:TP=-1.5:LRA=11",
            "-ar",
            "48000",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&out_path)
        .output();

    let ok = status.as_ref().is_ok_and(|o| o.status.success());
    if !ok {
        cleanup(&dir);
        return None;
    }
    let wav = std::fs::read(&out_path).ok();
    cleanup(&dir);
    let wav = wav?;
    let (sr, ch, pcm) = parse_pcm16_wav_chunks(&wav)?;
    Some((wav, sr, ch, pcm))
}

/// Cook decoded audio samples (with optional source bytes for `ffmpeg` `-20 LUFS` EBU R128
/// loudness normalization) into a `.wav` `.apak` entry under `audio/<stem>.wav`.
///
/// Falls back cleanly to pure-Rust RMS/peak `-20 LUFS` / `-1.5 dBTP` normalization when `ffmpeg`
/// is unavailable or when cooking short synthetic clips (< 0.5s) / 0-sample header-only stubs.
pub fn cook_audio_bytes(
    stem: &str,
    raw_bytes: Option<&[u8]>,
    src_ext: &str,
    samples: &[f32],
    sample_rate: u32,
    channels: u16,
) -> Result<CookedAudioAsset, String> {
    let clean_stem = sanitize_audio_stem(stem);
    let entry_name = format!("audio/{clean_stem}.wav");
    let sr = sample_rate.max(8_000);
    let ch = channels.max(1);
    let frames = samples.len() / usize::from(ch);
    let duration_secs = frames as f32 / sr as f32;

    if duration_secs >= 3.0 && !samples.is_empty() {
        if let Some(raw) = raw_bytes {
            if let Some((wav_bytes, out_sr, out_ch, pcm)) = try_ffmpeg_loudnorm_wav(raw, src_ext) {
                let (lufs, peak) = measure_lufs_and_peak(&pcm, out_ch);
                if (-24.0..=-16.0).contains(&lufs) && peak <= -1.4 {
                    let out_frames = pcm.len() / usize::from(out_ch.max(1));
                    return Ok(CookedAudioAsset {
                        entry_name,
                        sample_rate: out_sr,
                        channels: out_ch,
                        frame_count: out_frames,
                        duration_secs: out_frames as f32 / out_sr as f32,
                        lufs_estimated: lufs,
                        peak_dbfs: peak,
                        used_ffmpeg: true,
                        bytes: wav_bytes,
                    });
                }
            }
        }
    }

    // Pure-Rust fallback (also handles short fixtures and 0-sample header-only Ogg stubs cleanly).
    let pcm = if samples.is_empty() {
        vec![0.0f32; 64 * usize::from(ch)]
    } else {
        normalize_lufs_pure_rust(samples, ch, -20.0, -1.5)
    };
    let wav_bytes = encode_pcm16_wav_generic(&pcm, sr, ch);
    let (lufs, peak) = measure_lufs_and_peak(&pcm, ch);
    let out_frames = pcm.len() / usize::from(ch);
    Ok(CookedAudioAsset {
        entry_name,
        sample_rate: sr,
        channels: ch,
        frame_count: out_frames,
        duration_secs: out_frames as f32 / sr as f32,
        lufs_estimated: lufs,
        peak_dbfs: peak,
        used_ffmpeg: false,
        bytes: wav_bytes,
    })
}

#[cfg(test)]
mod audio_cook_tests {
    use super::*;

    #[test]
    fn audio_cook_normalizes_to_minus_20_lufs_and_packs_into_apak() {
        let sr = 48_000u32;
        let len = sr as usize; // 1.0s
        let sine: Vec<f32> = (0..len)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * (i as f32 / sr as f32)).sin() * 0.8)
            .collect();
        let wav_in = encode_pcm16_wav_generic(&sine, sr, 1);

        let cooked = cook_audio_bytes("hero_vo", Some(&wav_in), "wav", &sine, sr, 1)
            .expect("cook 1s wav");
        assert_eq!(cooked.entry_name, "audio/hero_vo.wav");
        assert!(
            (-24.0..=-16.0).contains(&cooked.lufs_estimated),
            "expected ~ -20 LUFS, got {}",
            cooked.lufs_estimated
        );
        assert!(
            cooked.peak_dbfs <= -1.4,
            "expected peak <= -1.5 dBTP, got {}",
            cooked.peak_dbfs
        );

        let long_len = (sr as usize) * 3 + (sr as usize) / 2; // 3.5s for ffmpeg EBU R128 window
        let long_sine: Vec<f32> = (0..long_len)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * (i as f32 / sr as f32)).sin() * 0.8)
            .collect();
        let long_wav = encode_pcm16_wav_generic(&long_sine, sr, 1);
        let cooked_long = cook_audio_bytes("long_vo", Some(&long_wav), "wav", &long_sine, sr, 1)
            .expect("cook 3.5s wav");
        assert!(
            (-24.0..=-16.0).contains(&cooked_long.lufs_estimated),
            "expected ~ -20 LUFS for 3.5s clip, got {}",
            cooked_long.lufs_estimated
        );
        assert!(
            cooked_long.peak_dbfs <= -1.4,
            "expected peak <= -1.5 dBTP for 3.5s clip, got {}",
            cooked_long.peak_dbfs
        );

        let has_ffmpeg = std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success());
        if has_ffmpeg {
            assert!(
                cooked_long.used_ffmpeg,
                "expected cooked_long.used_ffmpeg == true when ffmpeg is available on PATH"
            );
        }

        // Stereo pure-Rust fallback must sum channel powers per ITU-R BS.1770 / EBU R128
        let mut stereo_sine = Vec::with_capacity(long_len * 2);
        for &s in &long_sine {
            stereo_sine.push(s);
            stereo_sine.push(s);
        }
        let cooked_stereo = cook_audio_bytes("stereo_pure", None, "wav", &stereo_sine, sr, 2)
            .expect("cook stereo pure rust");
        assert!(!cooked_stereo.used_ffmpeg);
        assert!(
            (-21.0..=-19.0).contains(&cooked_stereo.lufs_estimated),
            "expected stereo pure-Rust LUFS in [-21.0, -19.0], got {}",
            cooked_stereo.lufs_estimated
        );
        if has_ffmpeg {
            let (integrated, _peak) = measure_ffmpeg_ebur128(&cooked_stereo.bytes, "stereo_pure");
            assert!(
                (-21.0..=-19.0).contains(&integrated),
                "expected stereo pure-Rust ebur128 LUFS in [-21.0, -19.0], got {integrated}"
            );
        }

        let stub = cook_audio_bytes("ambience", None, "ogg", &[], 44_100, 1)
            .expect("cook 0-sample header stub");
        assert_eq!(stub.entry_name, "audio/ambience.wav");
        assert!(!stub.bytes.is_empty());

        let mut writer = ApakWriter::new();
        writer.add_audio_entry(&cooked.entry_name, &cooked.bytes);
        writer.add_audio_entry(&stub.entry_name, &stub.bytes);
        let apak = writer.finish();

        let reader = ApakReader::open(&apak).expect("open apak");
        reader.verify_all().expect("verify checksums");
        assert!(reader.get("audio/hero_vo.wav").unwrap().is_some());
        assert!(reader.get("audio/ambience.wav").unwrap().is_some());
    }

    fn measure_ffmpeg_ebur128(wav_bytes: &[u8], tag: &str) -> (f32, f32) {
        let tmp_dir = std::env::temp_dir().join(format!(
            "aether_ebur128_{tag}_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let tmp_wav = tmp_dir.join(format!("{tag}.wav"));
        std::fs::write(&tmp_wav, wav_bytes).unwrap();
        let out = std::process::Command::new("ffmpeg")
            .args(["-nostats", "-i"])
            .arg(&tmp_wav)
            .args(["-af", "ebur128=peak=true", "-f", "null", "-"])
            .output()
            .expect("run ffmpeg ebur128");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        assert!(
            out.status.success(),
            "ffmpeg ebur128 failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        let integrated = stderr
            .lines()
            .rev()
            .find_map(|line| {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("I:") {
                    rest.split_whitespace().next()?.parse::<f32>().ok()
                } else {
                    None
                }
            })
            .expect("parse ffmpeg ebur128 integrated LUFS");
        let true_peak = stderr
            .lines()
            .rev()
            .find_map(|line| {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("Peak:") {
                    rest.split_whitespace().next()?.parse::<f32>().ok()
                } else {
                    None
                }
            })
            .expect("parse ffmpeg ebur128 true peak");
        (integrated, true_peak)
    }

    #[test]
    fn audio_cook_preserves_stereo_channels_and_lufs_with_ffmpeg() {
        let sr = 48_000u32;
        let frames_4s = (sr as usize) * 4;
        let mut stereo_4s = Vec::with_capacity(frames_4s * 2);
        let mut hard_pan_4s = Vec::with_capacity(frames_4s * 2);
        for i in 0..frames_4s {
            let s = (2.0 * std::f32::consts::PI * 440.0 * (i as f32 / sr as f32)).sin();
            stereo_4s.push(s * 0.8);
            stereo_4s.push(s * 0.8);
            hard_pan_4s.push(s * 0.5);
            hard_pan_4s.push(0.0);
        }

        let stereo_wav = encode_pcm16_wav_generic(&stereo_4s, sr, 2);
        let hard_pan_wav = encode_pcm16_wav_generic(&hard_pan_4s, sr, 2);

        let cooked_stereo =
            cook_audio_bytes("stereo_4s", Some(&stereo_wav), "wav", &stereo_4s, sr, 2)
                .expect("cook 4s stereo wav");
        assert_eq!(cooked_stereo.channels, 2);
        assert_eq!(cooked_stereo.frame_count, frames_4s);
        assert!(
            (-24.0..=-16.0).contains(&cooked_stereo.lufs_estimated),
            "expected stereo lufs_estimated in [-24.0, -16.0], got {}",
            cooked_stereo.lufs_estimated
        );
        assert!(
            cooked_stereo.peak_dbfs <= -1.4,
            "expected stereo peak_dbfs <= -1.4, got {}",
            cooked_stereo.peak_dbfs
        );

        let cooked_hard_pan = cook_audio_bytes(
            "hard_pan_4s",
            Some(&hard_pan_wav),
            "wav",
            &hard_pan_4s,
            sr,
            2,
        )
        .expect("cook 4s hard-panned stereo wav");
        assert_eq!(cooked_hard_pan.channels, 2);
        assert_eq!(cooked_hard_pan.frame_count, frames_4s);
        assert!(
            (-24.0..=-16.0).contains(&cooked_hard_pan.lufs_estimated),
            "expected hard-pan lufs_estimated in [-24.0, -16.0], got {}",
            cooked_hard_pan.lufs_estimated
        );
        assert!(
            cooked_hard_pan.peak_dbfs <= -1.4,
            "expected hard-pan peak_dbfs <= -1.4, got {}",
            cooked_hard_pan.peak_dbfs
        );

        let has_ffmpeg = std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success());
        if has_ffmpeg {
            assert!(
                cooked_stereo.used_ffmpeg,
                "expected 4s stereo clip to use ffmpeg loudnorm when ffmpeg is on PATH"
            );
            assert!(
                cooked_hard_pan.used_ffmpeg,
                "expected 4s hard-panned stereo clip to use ffmpeg loudnorm when ffmpeg is on PATH"
            );

            let (stereo_i, stereo_tp) =
                measure_ffmpeg_ebur128(&cooked_stereo.bytes, "stereo_4s");
            assert!(
                (-21.5..=-18.5).contains(&stereo_i),
                "expected 4s stereo ebur128 LUFS in [-21.5, -18.5], got {stereo_i}"
            );
            assert!(
                stereo_tp <= -1.4,
                "expected 4s stereo ebur128 true peak <= -1.4 dBTP, got {stereo_tp}"
            );

            let (pan_i, pan_tp) =
                measure_ffmpeg_ebur128(&cooked_hard_pan.bytes, "hard_pan_4s");
            assert!(
                (-21.5..=-18.5).contains(&pan_i),
                "expected 4s hard-panned stereo ebur128 LUFS in [-21.5, -18.5], got {pan_i}"
            );
            assert!(
                pan_tp <= -1.4,
                "expected 4s hard-panned stereo ebur128 true peak <= -1.4 dBTP, got {pan_tp}"
            );
        }
    }
}

// ============================================================================
// P07: Meshopt LOD Cooking, ORM Packer, Mip Pre-Filter & sRGB/Linear Validation
// ============================================================================

/// Cooked mesh LOD level with cache/overdraw/fetch-optimized index & vertex streams.
#[derive(Clone, Debug, PartialEq)]
pub struct CookedMeshLod {
    pub ratio: f32,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub vertex_count: usize,
    pub triangle_count: usize,
}

#[derive(Clone, Default)]
struct CookedPackVert {
    pos: [f32; 3],
    nrm: [f32; 3],
    uv: [f32; 2],
}

fn optimize_and_pack_lod(
    ratio: f32,
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> CookedMeshLod {
    let valid_indices: Vec<u32> = indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|tri| {
            let a = tri[0] as usize;
            let b = tri[1] as usize;
            let c = tri[2] as usize;
            a < positions.len()
                && b < positions.len()
                && c < positions.len()
                && a != b
                && b != c
                && c != a
        })
        .flatten()
        .copied()
        .collect();

    if positions.is_empty() || valid_indices.len() < 3 {
        return CookedMeshLod {
            ratio,
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            vertex_count: 0,
            triangle_count: 0,
        };
    }

    let mut opt_indices = meshopt::optimize_vertex_cache(&valid_indices, positions.len());
    meshopt::optimize_overdraw_in_place_decoder(&mut opt_indices, positions, 1.05);

    let packed_in: Vec<CookedPackVert> = (0..positions.len())
        .map(|i| CookedPackVert {
            pos: positions[i],
            nrm: normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]),
            uv: uvs.get(i).copied().unwrap_or([0.0, 0.0]),
        })
        .collect();

    let packed_out = meshopt::optimize_vertex_fetch(&mut opt_indices, &packed_in);
    let mut out_pos = Vec::with_capacity(packed_out.len());
    let mut out_nrm = Vec::with_capacity(packed_out.len());
    let mut out_uv = Vec::with_capacity(packed_out.len());
    for v in packed_out {
        out_pos.push(v.pos);
        out_nrm.push(v.nrm);
        out_uv.push(v.uv);
    }

    let vertex_count = out_pos.len();
    let triangle_count = opt_indices.len() / 3;
    CookedMeshLod {
        ratio,
        positions: out_pos,
        normals: out_nrm,
        uvs: out_uv,
        indices: opt_indices,
        vertex_count,
        triangle_count,
    }
}

/// Simplify a single mesh LOD level using `meshopt` (`simplify` + `simplify_sloppy` fallback
/// when attribute/border seams stall collapse, followed by vertex cache/overdraw/fetch optimization).
pub fn simplify_mesh_lod(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
    ratio: f32,
) -> CookedMeshLod {
    let clamped_ratio = if ratio.is_finite() {
        ratio.clamp(0.05, 1.0)
    } else {
        1.0
    };

    let valid_indices: Vec<u32> = indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|tri| {
            let a = tri[0] as usize;
            let b = tri[1] as usize;
            let c = tri[2] as usize;
            a < positions.len()
                && b < positions.len()
                && c < positions.len()
                && a != b
                && b != c
                && c != a
        })
        .flatten()
        .copied()
        .collect();

    if positions.is_empty() || valid_indices.len() < 3 {
        return CookedMeshLod {
            ratio: clamped_ratio,
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            vertex_count: 0,
            triangle_count: 0,
        };
    }

    let orig_tris = valid_indices.len() / 3;
    if clamped_ratio >= 0.995 || orig_tris <= 1 {
        return optimize_and_pack_lod(clamped_ratio, positions, normals, uvs, &valid_indices);
    }

    let target_tris = ((orig_tris as f32) * clamped_ratio)
        .round()
        .max(1.0)
        .min((orig_tris - 1).max(1) as f32) as usize;
    let target_indices = target_tris * 3;

    // 1. High-quality edge-collapse QEM simplification (Permissive allows collapsing UV seams).
    let mut simplified = meshopt::simplify_decoder(
        &valid_indices,
        positions,
        target_indices,
        0.25,
        meshopt::SimplifyOptions::Permissive,
        None,
    );

    // 2. Retry with Prune if disconnected parts or tight error prevented reaching target_indices.
    if simplified.len() > target_indices || simplified.len() < 3 {
        let pruned = meshopt::simplify_decoder(
            &valid_indices,
            positions,
            target_indices,
            1.0,
            meshopt::SimplifyOptions::Permissive | meshopt::SimplifyOptions::Prune,
            None,
        );
        if pruned.len() >= 3 && (simplified.len() < 3 || pruned.len() < simplified.len()) {
            simplified = pruned;
        }
    }

    // 3. Sloppy fallback guarantees reduction on split-vertex / hard-normal glTF shells.
    if simplified.len() > target_indices || simplified.len() < 3 {
        let sloppy = meshopt::simplify_sloppy_decoder(
            &valid_indices,
            positions,
            target_indices,
            1.0,
            None,
        );
        if sloppy.len() >= 3 && (simplified.len() < 3 || sloppy.len() < simplified.len()) {
            simplified = sloppy;
        }
    }

    if simplified.len() < 3 || simplified.len() > valid_indices.len() {
        simplified = valid_indices;
    }

    optimize_and_pack_lod(clamped_ratio, positions, normals, uvs, &simplified)
}

/// Generate a monotonic chain of optimized mesh LODs for `ratios` (e.g. `&[1.0, 0.75, 0.50, 0.25]`).
/// Guarantees non-increasing triangle counts across decreasing ratios (`counts[i] <= counts[i-1]`,
/// and `counts.last() < counts.first()` whenever the source mesh has `> 4` triangles).
pub fn cook_mesh_lods(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
    ratios: &[f32],
) -> Vec<CookedMeshLod> {
    if ratios.is_empty() {
        return Vec::new();
    }
    let mut lods: Vec<CookedMeshLod> = Vec::with_capacity(ratios.len());
    for &raw_ratio in ratios {
        let r = if raw_ratio.is_finite() {
            raw_ratio.clamp(0.05, 1.0)
        } else {
            1.0
        };
        let mut lod = simplify_mesh_lod(positions, normals, uvs, indices, r);
        if let Some(prev) = lods.last() {
            if r < prev.ratio && prev.triangle_count > 4 && lod.triangle_count >= prev.triangle_count
            {
                let sub_ratio = (r / prev.ratio.max(0.05)).clamp(0.05, 0.9);
                let chained = simplify_mesh_lod(
                    &prev.positions,
                    &prev.normals,
                    &prev.uvs,
                    &prev.indices,
                    sub_ratio,
                );
                if chained.triangle_count > 0 && chained.triangle_count < lod.triangle_count {
                    lod = CookedMeshLod {
                        ratio: r,
                        ..chained
                    };
                }
            }
            if r <= prev.ratio && lod.triangle_count > prev.triangle_count {
                lod = CookedMeshLod {
                    ratio: r,
                    ..prev.clone()
                };
            }
        }
        lods.push(lod);
    }
    lods
}

fn extract_channel_sample(buf: &[u8], pixel_idx: usize, pixel_count: usize) -> u8 {
    if buf.len() == pixel_count {
        buf[pixel_idx]
    } else {
        buf[pixel_idx * 4]
    }
}

/// Pack separate Ambient Occlusion (`R`), Roughness (`G`), and Metallic (`B`) channels into
/// a linear RGBA8 ORM texture (`R = AO`, `G = Roughness`, `B = Metallic`, `A = 255`).
///
/// Each input slice may be either single-channel (`width * height` bytes) or RGBA8
/// (`width * height * 4` bytes, reading the red/first byte per texel).
pub fn pack_orm_rgba(
    ao: &[u8],
    roughness: &[u8],
    metallic: &[u8],
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("pack_orm_rgba requires non-zero width and height".to_string());
    }
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| "pack_orm_rgba dimensions overflow".to_string())?;
    let rgba_count = pixel_count
        .checked_mul(4)
        .ok_or_else(|| "pack_orm_rgba RGBA byte count overflow".to_string())?;

    for (name, buf) in [("ao", ao), ("roughness", roughness), ("metallic", metallic)] {
        if buf.len() != pixel_count && buf.len() != rgba_count {
            return Err(format!(
                "pack_orm_rgba '{name}' buffer length {} does not match {}x{} (expected {} or {} bytes)",
                buf.len(),
                width,
                height,
                pixel_count,
                rgba_count
            ));
        }
    }

    let mut out = vec![0u8; rgba_count];
    for i in 0..pixel_count {
        let base = i * 4;
        out[base] = extract_channel_sample(ao, i, pixel_count);
        out[base + 1] = extract_channel_sample(roughness, i, pixel_count);
        out[base + 2] = extract_channel_sample(metallic, i, pixel_count);
        out[base + 3] = 255;
    }
    Ok(out)
}

/// Generate a full RGBA8 mipmap chain down to `1x1` using gamma-correct sRGB box filtering
/// when `is_srgb == true` and direct linear averaging when `is_srgb == false`.
pub fn generate_mip_chain_rgba8(
    width: u32,
    height: u32,
    rgba: &[u8],
    is_srgb: bool,
) -> Vec<(u32, u32, Vec<u8>)> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if rgba.len() != expected {
        return Vec::new();
    }

    let lut = srgb_decode_lut();
    let enc = srgb_encode_lut();
    let mut chain: Vec<(u32, u32, Vec<u8>)> = Vec::with_capacity(16);
    chain.push((width, height, rgba.to_vec()));
    while chain.last().is_some_and(|l| l.0 > 1 || l.1 > 1) {
        let (cur_w, cur_h, next) = {
            let (cw, ch, cd) = chain.last().expect("chain is never empty");
            let (nw, nh) = ((*cw / 2).max(1), (*ch / 2).max(1));
            let mut out = vec![0u8; (nw as usize) * (nh as usize) * 4];
            let (cwz, wz) = (*cw as usize, nw as usize);
            for ny in 0..nh as usize {
                let sy0 = (ny * 2).min(*ch as usize - 1);
                let sy1 = (ny * 2 + 1).min(*ch as usize - 1);
                let (r0, r1) = (&cd[sy0 * cwz * 4..(sy0 + 1) * cwz * 4], &cd[sy1 * cwz * 4..(sy1 + 1) * cwz * 4]);
                let dst_row = &mut out[ny * wz * 4..(ny + 1) * wz * 4];
                for nx in 0..wz {
                    let sx0 = (nx * 2).min(cwz - 1) * 4;
                    let sx1 = (nx * 2 + 1).min(cwz - 1) * 4;
                    let taps = [&r0[sx0..sx0 + 4], &r0[sx1..sx1 + 4], &r1[sx0..sx0 + 4], &r1[sx1..sx1 + 4]];
                    let d = &mut dst_row[nx * 4..nx * 4 + 4];
                    for c in 0..3 {
                        if is_srgb {
                            let acc = lut[usize::from(taps[0][c])] + lut[usize::from(taps[1][c])] + lut[usize::from(taps[2][c])] + lut[usize::from(taps[3][c])];
                            d[c] = enc[((acc * 0.25).clamp(0.0, 1.0) * 16383.0 + 0.5) as usize];
                        } else {
                            let acc = u32::from(taps[0][c]) + u32::from(taps[1][c]) + u32::from(taps[2][c]) + u32::from(taps[3][c]);
                            d[c] = ((acc + 2) >> 2) as u8;
                        }
                    }
                    let a = u32::from(taps[0][3]) + u32::from(taps[1][3]) + u32::from(taps[2][3]) + u32::from(taps[3][3]);
                    d[3] = ((a + 2) >> 2) as u8;
                }
            }
            (nw, nh, out)
        };
        chain.push((cur_w, cur_h, next));
    }

    chain
}

fn srgb_decode_lut() -> &'static [f32; 256] {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0f32; 256];
        for (i, v) in t.iter_mut().enumerate() {
            *v = srgb_u8_to_linear(i as u8);
        }
        t
    })
}

/// linear (16384 steps) to sRGB byte.
fn srgb_encode_lut() -> &'static [u8; 16384] {
    static LUT: std::sync::OnceLock<Box<[u8; 16384]>> = std::sync::OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = Box::new([0u8; 16384]);
        for (i, v) in t.iter_mut().enumerate() {
            *v = linear_to_srgb_u8(i as f32 / 16383.0);
        }
        t
    })
}

fn extract_asset_stem_lower(path_hint: &str) -> String {
    let file_name = Path::new(path_hint)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path_hint);
    let asset_name = file_name
        .strip_suffix(aether_core::asset_meta::ASSET_META_EXT)
        .unwrap_or(file_name);
    let stem = Path::new(asset_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(asset_name);
    stem.to_ascii_lowercase()
}

pub fn is_linear_only_stem(stem: &str) -> bool {
    let stem_lower = stem.to_ascii_lowercase();
    if stem_lower == "metallic_roughness"
        || stem_lower.ends_with("_metallic_roughness")
        || stem_lower.starts_with("metallic_roughness_")
        || stem_lower.contains("_metallic_roughness_")
    {
        return true;
    }
    stem_lower.split(['_', '-', '.']).any(|tok| {
        matches!(
            tok,
            "orm" | "arm" | "mrao" | "roughness" | "metallic" | "normal"
        )
    })
}

/// Validate that ORM/linear-data textures in `.aether.meta` are never marked with `color_space == "srgb"`.
pub fn validate_orm_meta(
    meta: &aether_core::asset_meta::AssetMeta,
    path_hint: &str,
) -> Result<(), String> {
    let Some(cs) = meta
        .import_settings
        .get("color_space")
        .and_then(|v| v.as_str())
    else {
        return Ok(());
    };
    let cs_lower = cs.trim().to_ascii_lowercase();
    if cs_lower != "srgb" {
        return Ok(());
    }

    let role = meta
        .import_settings
        .get("channel_role")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    if let Some(role_lower) = role {
        let requires_linear = matches!(
            role_lower.as_str(),
            "orm" | "arm" | "metallic_roughness" | "normal" | "ao" | "roughness" | "metallic"
        );
        if requires_linear {
            return Err(format!(
                "ORM/linear color-space error in '{path_hint}': channel_role '{role_lower}' cannot use color_space 'srgb'; must be 'linear'"
            ));
        }
        return Ok(());
    }

    let stem_lower = extract_asset_stem_lower(path_hint);
    if is_linear_only_stem(&stem_lower) {
        return Err(format!(
            "ORM/linear color-space error in '{path_hint}': linear-only filename stem '{stem_lower}' cannot use color_space 'srgb'; must be 'linear'"
        ));
    }
    Ok(())
}

/// Recursively scan `root` for `*.aether.meta` files and validate ORM/linear color-space rules.
/// Returns the number of `.aether.meta` files checked on success, or the first validation error.
pub fn validate_orm_directory(root: &Path) -> Result<usize, String> {
    if !root.exists() {
        return Err(format!(
            "ORM validation root '{}' does not exist",
            root.display()
        ));
    }
    let mut meta_files = Vec::new();
    collect_orm_meta_files_recursive(root, &mut meta_files)?;
    meta_files.sort();
    for meta_path in &meta_files {
        let meta = aether_core::asset_meta::AssetRegistry::validate_meta_file(meta_path)?;
        validate_orm_meta(&meta, &meta_path.display().to_string())?;
    }
    Ok(meta_files.len())
}

// ============================================================================
// Steam / USCO Build-Time AI Provenance Manifest (`P16`)
// ============================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct ProvenanceAiDetails {
    pub origin: String,
    pub ai_generated: bool,
    pub human_authored: bool,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub prompt_hash: Option<String>,
    pub human_authored_ratio: f32,
    pub human_edits: Vec<String>,
    pub disclose_steam: bool,
}

impl ProvenanceAiDetails {
    pub fn to_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert("origin".to_string(), serde_json::json!(self.origin));
        map.insert("ai_generated".to_string(), serde_json::json!(self.ai_generated));
        map.insert("human_authored".to_string(), serde_json::json!(self.human_authored));
        if let Some(p) = &self.provider {
            map.insert("provider".to_string(), serde_json::json!(p));
        }
        if let Some(m) = &self.model {
            map.insert("model".to_string(), serde_json::json!(m));
        }
        if let Some(h) = &self.prompt_hash {
            map.insert("prompt_hash".to_string(), serde_json::json!(h));
        }
        map.insert(
            "human_authored_ratio".to_string(),
            serde_json::json!(self.human_authored_ratio),
        );
        if !self.human_edits.is_empty() {
            map.insert("human_edits".to_string(), serde_json::json!(self.human_edits));
        }
        map.insert("disclose_steam".to_string(), serde_json::json!(self.disclose_steam));
        serde_json::Value::Object(map)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProvenanceAssetRecord {
    pub asset_id: String,
    pub path: String,
    pub kind: String,
    pub ai_provenance: ProvenanceAiDetails,
}

impl ProvenanceAssetRecord {
    /// Construct a validated [`ProvenanceAssetRecord`] from an asset's ID, path, kind, and
    /// optional `.aether.meta` [`AiProvenance`]. Synthesizes a `human_only` record when `prov`
    /// is `None`.
    pub fn from_asset_meta(
        asset_id: aether_core::asset_meta::AssetId,
        rel_path: &str,
        kind: &str,
        prov: Option<&aether_core::asset_meta::AiProvenance>,
    ) -> Result<Self, String> {
        let norm_path = rel_path.trim().replace('\\', "/");
        if norm_path.is_empty() {
            return Err("provenance asset record requires a non-empty path".to_string());
        }
        let kind_clean = if kind.trim().is_empty() {
            "asset".to_string()
        } else {
            kind.trim().to_string()
        };

        let details = match prov {
            Some(p) => {
                aether_core::asset_meta::validate_provenance_meta(p, &norm_path)?;
                let origin_norm = p.origin.trim().to_ascii_lowercase();
                let is_human_only_origin = matches!(
                    origin_norm.as_str(),
                    "human_only" | "human" | "procedural"
                );
                let is_ai_origin = !is_human_only_origin
                    && (origin_norm.contains("ai") || origin_norm == "hybrid");
                let ai_generated = p.ai_generated.unwrap_or(is_ai_origin);
                if is_human_only_origin && ai_generated {
                    return Err(format!(
                        "contradictory ai_provenance in '{norm_path}': origin '{origin_norm}' cannot have ai_generated=true"
                    ));
                }
                if origin_norm == "ai_generated" && p.ai_generated == Some(false) {
                    return Err(format!(
                        "contradictory ai_provenance in '{norm_path}': origin 'ai_generated' cannot have ai_generated=false"
                    ));
                }
                let default_ratio = match origin_norm.as_str() {
                    "human_only" | "human" | "procedural" => 1.0,
                    "ai_generated" => 0.0,
                    _ => 0.5,
                };
                let ratio = p.human_authored_ratio.unwrap_or(default_ratio);
                let human_authored = matches!(
                    origin_norm.as_str(),
                    "human_only" | "human" | "procedural"
                ) || (origin_norm != "ai_generated" && ratio > 0.0);
                let disclose_steam = p
                    .disclose_steam
                    .unwrap_or(ai_generated || is_ai_origin);
                ProvenanceAiDetails {
                    origin: origin_norm,
                    ai_generated,
                    human_authored,
                    provider: p.provider.clone().or_else(|| p.generator.clone()),
                    model: p.model.clone(),
                    prompt_hash: p.prompt_hash.clone(),
                    human_authored_ratio: ratio,
                    human_edits: p.human_edits.clone(),
                    disclose_steam,
                }
            }
            None => ProvenanceAiDetails {
                origin: "human_only".to_string(),
                ai_generated: false,
                human_authored: true,
                provider: None,
                model: None,
                prompt_hash: None,
                human_authored_ratio: 1.0,
                human_edits: Vec::new(),
                disclose_steam: false,
            },
        };

        Ok(Self {
            asset_id: asset_id.to_string(),
            path: norm_path,
            kind: kind_clean,
            ai_provenance: details,
        })
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "asset_id": self.asset_id,
            "path": self.path,
            "kind": self.kind,
            "ai_provenance": self.ai_provenance.to_json(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SteamDisclosureSummary {
    pub uses_generative_ai: bool,
    pub contains_ai_generated: bool,
    pub disclosure_required: bool,
    pub ai_asset_count: usize,
    pub human_only_count: usize,
    pub summary: String,
}

impl SteamDisclosureSummary {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "uses_generative_ai": self.uses_generative_ai,
            "contains_ai_generated": self.contains_ai_generated,
            "disclosure_required": self.disclosure_required,
            "ai_asset_count": self.ai_asset_count,
            "human_only_count": self.human_only_count,
            "summary": self.summary,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UscoAuthorshipAudit {
    pub total_assets: usize,
    pub human_authored_ratio: f32,
    pub human_only_count: usize,
    pub ai_assisted_count: usize,
    pub ai_generated_count: usize,
    pub requires_copyright_disclaimer: bool,
}

impl UscoAuthorshipAudit {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "total_assets": self.total_assets,
            "human_authored_ratio": self.human_authored_ratio,
            "human_only_count": self.human_only_count,
            "ai_assisted_count": self.ai_assisted_count,
            "ai_generated_count": self.ai_generated_count,
            "requires_copyright_disclaimer": self.requires_copyright_disclaimer,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProvenanceManifest {
    pub schema_version: u32,
    pub assets: Vec<ProvenanceAssetRecord>,
    pub steam_disclosure: SteamDisclosureSummary,
    pub usco_audit: UscoAuthorshipAudit,
}

impl ProvenanceManifest {
    pub fn to_json(&self) -> serde_json::Value {
        let assets_json: Vec<serde_json::Value> =
            self.assets.iter().map(ProvenanceAssetRecord::to_json).collect();
        serde_json::json!({
            "schema_version": self.schema_version,
            "assets": assets_json,
            "steam_disclosure": self.steam_disclosure.to_json(),
            "usco_audit": self.usco_audit.to_json(),
        })
    }

    pub fn to_json_pretty(&self) -> Result<String, String> {
        serde_json::to_string_pretty(&self.to_json()).map_err(|e| e.to_string())
    }
}

/// Build and validate a build-time Steam / USCO [`ProvenanceManifest`] from asset provenance records.
pub fn build_provenance_manifest(
    records: &[ProvenanceAssetRecord],
) -> Result<ProvenanceManifest, String> {
    if records.is_empty() {
        return Err("cannot build provenance manifest: asset list is empty".to_string());
    }

    let mut normalized_records = Vec::with_capacity(records.len());
    let mut ai_asset_count = 0usize;
    let mut human_only_count = 0usize;
    let mut ai_assisted_count = 0usize;
    let mut ai_generated_count = 0usize;
    let mut ratio_sum = 0.0f64;

    for rec in records {
        let parsed_id: aether_core::asset_meta::AssetId = rec.asset_id.parse()?;
        if rec.path.trim().is_empty() {
            return Err(format!(
                "invalid provenance record for asset '{}': path cannot be empty",
                parsed_id
            ));
        }
        let origin_lower = rec.ai_provenance.origin.trim().to_ascii_lowercase();
        if !aether_core::asset_meta::is_valid_provenance_origin(&origin_lower) {
            return Err(format!(
                "invalid provenance origin '{}' on asset '{}'",
                rec.ai_provenance.origin, rec.path
            ));
        }
        let ratio = rec.ai_provenance.human_authored_ratio;
        if !ratio.is_finite() || !(0.0..=1.0).contains(&ratio) {
            return Err(format!(
                "invalid human_authored_ratio ({ratio}) on asset '{}'; expected [0.0, 1.0]",
                rec.path
            ));
        }

        let is_human_only_origin = matches!(
            origin_lower.as_str(),
            "human_only" | "human" | "procedural"
        );
        if is_human_only_origin && rec.ai_provenance.ai_generated {
            return Err(format!(
                "contradictory provenance on '{}': origin '{origin_lower}' with ai_generated=true",
                rec.path
            ));
        }
        if origin_lower == "ai_generated" && !rec.ai_provenance.ai_generated {
            return Err(format!(
                "contradictory provenance on '{}': origin 'ai_generated' with ai_generated=false",
                rec.path
            ));
        }
        let is_ai = rec.ai_provenance.ai_generated
            || (!is_human_only_origin
                && (origin_lower.contains("ai") || origin_lower == "hybrid"));

        if is_ai {
            ai_asset_count += 1;
            if origin_lower == "ai_generated" {
                ai_generated_count += 1;
            } else {
                ai_assisted_count += 1;
            }
        } else {
            human_only_count += 1;
        }
        ratio_sum += f64::from(ratio);

        let mut norm_rec = rec.clone();
        norm_rec.asset_id = parsed_id.to_string();
        norm_rec.ai_provenance.origin = origin_lower;
        normalized_records.push(norm_rec);
    }

    let any_ai = ai_asset_count > 0;
    let summary = if any_ai {
        format!(
            "Pre-rendered / live-pipeline build contains {ai_asset_count} AI-assisted or AI-generated asset(s) and {human_only_count} human-authored asset(s); Steam AI disclosure required."
        )
    } else {
        format!(
            "All {human_only_count} asset(s) are strictly human-authored/procedural; no generative AI disclosure required."
        )
    };
    let mean_ratio = (ratio_sum / normalized_records.len() as f64) as f32;

    Ok(ProvenanceManifest {
        schema_version: 1,
        assets: normalized_records,
        steam_disclosure: SteamDisclosureSummary {
            uses_generative_ai: any_ai,
            contains_ai_generated: any_ai,
            disclosure_required: any_ai,
            ai_asset_count,
            human_only_count,
            summary,
        },
        usco_audit: UscoAuthorshipAudit {
            total_assets: records.len(),
            human_authored_ratio: mean_ratio,
            human_only_count,
            ai_assisted_count,
            ai_generated_count,
            requires_copyright_disclaimer: any_ai,
        },
    })
}

fn collect_orm_meta_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let rd = std::fs::read_dir(dir)
        .map_err(|e| format!("failed to read directory '{}': {e}", dir.display()))?;
    for entry_res in rd {
        let entry = entry_res
            .map_err(|e| format!("failed reading directory entry in '{}': {e}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            collect_orm_meta_files_recursive(&path, out)?;
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.ends_with(aether_core::asset_meta::ASSET_META_EXT) {
                out.push(path);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod p07_cook_tests {
    use super::*;
    use aether_core::asset_meta::{AssetId, AssetMeta, AssetRegistry};
    use serde_json::Value;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU64, Ordering};

    type SplitMeshData = (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>);

    fn make_uv_sphere_split(lat_steps: usize, lon_steps: usize) -> SplitMeshData {
        // Build a sphere with intentionally split per-face vertices (like hard-normal / UV-seam glTF meshes)
        let mut base_pos = Vec::new();
        let mut base_nrm = Vec::new();
        let mut base_uv = Vec::new();
        for iy in 0..=lat_steps {
            let v = iy as f32 / lat_steps as f32;
            let theta = v * std::f32::consts::PI;
            for ix in 0..=lon_steps {
                let u = ix as f32 / lon_steps as f32;
                let phi = u * std::f32::consts::TAU;
                let x = theta.sin() * phi.cos();
                let y = theta.cos();
                let z = theta.sin() * phi.sin();
                base_pos.push([x, y, z]);
                base_nrm.push([x, y, z]);
                base_uv.push([u, v]);
            }
        }
        let stride = lon_steps + 1;
        let mut pos = Vec::new();
        let mut nrm = Vec::new();
        let mut uv = Vec::new();
        let mut idx = Vec::new();
        let mut push_tri = |a: usize, b: usize, c: usize| {
            let base = pos.len() as u32;
            for k in [a, b, c] {
                pos.push(base_pos[k]);
                nrm.push(base_nrm[k]);
                uv.push(base_uv[k]);
            }
            idx.extend_from_slice(&[base, base + 1, base + 2]);
        };
        for iy in 0..lat_steps {
            for ix in 0..lon_steps {
                let i0 = iy * stride + ix;
                let i1 = i0 + 1;
                let i2 = i0 + stride;
                let i3 = i2 + 1;
                if iy > 0 {
                    push_tri(i0, i2, i1);
                }
                if iy + 1 < lat_steps {
                    push_tri(i1, i2, i3);
                }
            }
        }
        (pos, nrm, uv, idx)
    }

    #[test]
    fn meshopt_lods_are_strictly_non_increasing_even_on_split_vertex_meshes() {
        let (pos, nrm, uv, idx) = make_uv_sphere_split(16, 24);
        let orig_tris = idx.len() / 3;
        assert!(orig_tris > 400);

        let lods = cook_mesh_lods(&pos, &nrm, &uv, &idx, &[1.0, 0.75, 0.50, 0.25]);
        assert_eq!(lods.len(), 4);
        let counts: Vec<usize> = lods.iter().map(|l| l.triangle_count).collect();
        assert_eq!(counts[0], orig_tris);
        assert!(counts[0] >= counts[1], "counts={counts:?}");
        assert!(counts[1] >= counts[2], "counts={counts:?}");
        assert!(counts[2] >= counts[3], "counts={counts:?}");
        assert!(counts[3] < counts[0], "counts={counts:?}");
        assert!(counts[3] > 0, "counts={counts:?}");

        // Independent single-ratio calls (matching native_generate_lod) also stay monotonic
        let r75 = simplify_mesh_lod(&pos, &nrm, &uv, &idx, 0.75).triangle_count;
        let r50 = simplify_mesh_lod(&pos, &nrm, &uv, &idx, 0.50).triangle_count;
        let r25 = simplify_mesh_lod(&pos, &nrm, &uv, &idx, 0.25).triangle_count;
        assert!(orig_tris >= r75 && r75 >= r50 && r50 >= r25 && r25 < orig_tris && r25 > 0);
    }

    #[test]
    fn pack_orm_and_mip_chain_srgb_vs_linear() {
        let ao = [200u8, 100, 50, 25];
        let rough = [128u8, 64, 32, 16];
        let metal = [255u8, 0, 128, 64];
        let orm = pack_orm_rgba(&ao, &rough, &metal, 2, 2).expect("pack ORM");
        assert_eq!(orm.len(), 16);
        assert_eq!(&orm[0..4], &[200, 128, 255, 255]);
        assert_eq!(&orm[4..8], &[100, 64, 0, 255]);

        // Linear mip chain averages byte values directly
        let lin_mips = generate_mip_chain_rgba8(2, 2, &orm, false);
        assert_eq!(lin_mips.len(), 2);
        assert_eq!(lin_mips[1].0, 1);
        assert_eq!(lin_mips[1].1, 1);
        let expected_r_lin = ((200 + 100 + 50 + 25) as f32 / 4.0).round() as u8;
        assert_eq!(lin_mips[1].2[0], expected_r_lin);

        // sRGB mip chain averages in linear light (black + white -> ~188 sRGB, not 128)
        let checker = [
            0u8, 0, 0, 255,
            255, 255, 255, 255,
            0, 0, 0, 255,
            255, 255, 255, 255,
        ];
        let srgb_mips = generate_mip_chain_rgba8(2, 2, &checker, true);
        assert_eq!(srgb_mips.len(), 2);
        assert!(
            srgb_mips[1].2[0] > 180 && srgb_mips[1].2[0] < 195,
            "sRGB 50% linear average must be ~188, got {}",
            srgb_mips[1].2[0]
        );
    }

    #[test]
    fn validate_orm_rejects_srgb_and_accepts_linear() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join("..")
                    .join("target-test")
            });
        let dir = base
            .join("asset_cook_orm_tests")
            .join(format!("t_{}_{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut bad_settings = BTreeMap::new();
        bad_settings.insert("channel_role".to_string(), Value::from("orm"));
        bad_settings.insert("color_space".to_string(), Value::from("srgb"));
        let bad_meta = AssetMeta {
            schema_version: 1,
            asset_id: AssetId::new_v4(),
            kind: "texture".to_string(),
            source_hash: "deadbeef12345678".to_string(),
            import_settings: bad_settings,
            ai_provenance: None,
        };
        let err = validate_orm_meta(&bad_meta, "crate_orm.png").unwrap_err();
        assert!(err.to_ascii_lowercase().contains("orm"));
        assert!(err.to_ascii_lowercase().contains("srgb"));
        assert!(err.to_ascii_lowercase().contains("linear"));

        let bad_meta_path = dir.join("crate_orm.png.aether.meta");
        AssetRegistry::write_meta_file(&bad_meta_path, &bad_meta).unwrap();
        assert!(validate_orm_directory(&dir).is_err());

        // Fix color_space -> linear
        let mut good_meta = bad_meta;
        good_meta
            .import_settings
            .insert("color_space".to_string(), Value::from("linear"));
        AssetRegistry::write_meta_file(&bad_meta_path, &good_meta).unwrap();
        assert_eq!(validate_orm_directory(&dir).unwrap(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_orm_rejects_omitted_channel_role_on_linear_stems_with_srgb() {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join("..")
                    .join("target-test")
            });
        let dir = base
            .join("asset_cook_orm_stem_tests")
            .join(format!("t_{}_{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut srgb_only = BTreeMap::new();
        srgb_only.insert("color_space".to_string(), Value::from("srgb"));
        let srgb_meta = AssetMeta {
            schema_version: 1,
            asset_id: AssetId::new_v4(),
            kind: "texture".to_string(),
            source_hash: "deadbeef12345678".to_string(),
            import_settings: srgb_only,
            ai_provenance: None,
        };

        for bad_name in [
            "hero_orm.png",
            "hero_arm.png",
            "hero_metallic_roughness.png",
            "hero_roughness.png",
            "hero_metallic.png",
            "hero_normal.png",
        ] {
            let err = validate_orm_meta(&srgb_meta, bad_name).unwrap_err();
            let lower = err.to_ascii_lowercase();
            assert!(lower.contains("orm"), "{err}");
            assert!(lower.contains("srgb"), "{err}");
            assert!(lower.contains("linear"), "{err}");
        }

        // Non-linear-only texture stems with srgb and no channel_role must still pass.
        assert!(validate_orm_meta(&srgb_meta, "hero_albedo.png").is_ok());
        assert!(validate_orm_meta(&srgb_meta, "warm_albedo.png").is_ok());

        let meta_path = dir.join("hero_orm.png.aether.meta");
        AssetRegistry::write_meta_file(&meta_path, &srgb_meta).unwrap();
        let dir_err = validate_orm_directory(&dir).unwrap_err();
        let lower = dir_err.to_ascii_lowercase();
        assert!(lower.contains("orm") && lower.contains("srgb") && lower.contains("linear"), "{dir_err}");

        let mut linear_meta = srgb_meta;
        linear_meta
            .import_settings
            .insert("color_space".to_string(), Value::from("linear"));
        AssetRegistry::write_meta_file(&meta_path, &linear_meta).unwrap();
        assert_eq!(validate_orm_directory(&dir).unwrap(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn provenance_manifest_classifies_human_only_vs_mixed_ai_assets() {
        use aether_core::asset_meta::AiProvenance;

        let human_id = AssetId::new_v4();
        let human_rec = ProvenanceAssetRecord::from_asset_meta(
            human_id,
            "meshes/hand_crafted.glb",
            "mesh",
            Some(&AiProvenance {
                origin: "human_only".to_string(),
                ai_generated: Some(false),
                provider: Some("blender".to_string()),
                human_authored_ratio: Some(1.0),
                disclose_steam: Some(false),
                ..Default::default()
            }),
        )
        .unwrap();

        let human_only_manifest = build_provenance_manifest(std::slice::from_ref(&human_rec)).unwrap();
        assert!(!human_only_manifest.steam_disclosure.uses_generative_ai);
        assert!(!human_only_manifest.steam_disclosure.contains_ai_generated);
        assert!(!human_only_manifest.steam_disclosure.disclosure_required);
        assert_eq!(human_only_manifest.usco_audit.human_only_count, 1);
        assert!(!human_only_manifest.usco_audit.requires_copyright_disclaimer);

        let ai_id = AssetId::new_v4();
        let ai_rec = ProvenanceAssetRecord::from_asset_meta(
            ai_id,
            "meshes/ai_scatter.glb",
            "mesh",
            Some(&AiProvenance {
                origin: "ai_assisted".to_string(),
                ai_generated: Some(true),
                provider: Some("forge3d_local".to_string()),
                model: Some("sdxl-pbr-1.0".to_string()),
                human_authored_ratio: Some(0.6),
                human_edits: vec!["uv_layout".to_string()],
                disclose_steam: Some(true),
                ..Default::default()
            }),
        )
        .unwrap();

        let mixed = build_provenance_manifest(&[human_rec, ai_rec]).unwrap();
        assert!(mixed.steam_disclosure.uses_generative_ai);
        assert!(mixed.steam_disclosure.contains_ai_generated);
        assert!(mixed.steam_disclosure.disclosure_required);
        assert_eq!(mixed.steam_disclosure.ai_asset_count, 1);
        assert_eq!(mixed.steam_disclosure.human_only_count, 1);
        assert_eq!(mixed.usco_audit.total_assets, 2);
        assert!((mixed.usco_audit.human_authored_ratio - 0.8).abs() < 1e-5);
        assert!(mixed.usco_audit.requires_copyright_disclaimer);
    }

    #[test]
    fn provenance_manifest_rejects_unrecognized_origin_and_bad_ratio() {
        use aether_core::asset_meta::AiProvenance;

        let err = ProvenanceAssetRecord::from_asset_meta(
            AssetId::new_v4(),
            "meshes/mystery.glb",
            "mesh",
            Some(&AiProvenance {
                origin: "alien_unknown_origin_999".to_string(),
                human_authored_ratio: Some(0.5),
                ..Default::default()
            }),
        )
        .unwrap_err();
        assert!(err.contains("alien_unknown_origin_999"), "{err}");

        assert!(build_provenance_manifest(&[]).is_err());
    }

    #[test]
    fn build_provenance_manifest_treats_hybrid_origin_as_ai_assisted() {
        let rec = ProvenanceAssetRecord {
            asset_id: AssetId::new_v4().to_string(),
            path: "textures/hybrid_trim.png".to_string(),
            kind: "texture".to_string(),
            ai_provenance: ProvenanceAiDetails {
                origin: "hybrid".to_string(),
                ai_generated: false,
                human_authored: true,
                provider: Some("comfyui_local".to_string()),
                model: None,
                prompt_hash: None,
                human_authored_ratio: 0.5,
                human_edits: vec!["paintover".to_string()],
                disclose_steam: true,
            },
        };
        let manifest = build_provenance_manifest(&[rec]).unwrap();
        assert!(manifest.steam_disclosure.uses_generative_ai);
        assert_eq!(manifest.steam_disclosure.ai_asset_count, 1);
        assert_eq!(manifest.usco_audit.ai_assisted_count, 1);
        assert_eq!(manifest.usco_audit.human_only_count, 0);
    }

    #[test]
    fn provenance_rejects_contradictory_origin_and_ai_generated_flag_t5() {
        use aether_core::asset_meta::AiProvenance;

        for origin in ["human_only", "human", "procedural"] {
            let err = ProvenanceAssetRecord::from_asset_meta(
                AssetId::new_v4(),
                "textures/contradict.png",
                "texture",
                Some(&AiProvenance {
                    origin: origin.to_string(),
                    ai_generated: Some(true),
                    human_authored_ratio: Some(0.0),
                    ..Default::default()
                }),
            )
            .unwrap_err();
            assert!(err.contains("contradictory"), "{err}");

            let bad_rec = ProvenanceAssetRecord {
                asset_id: AssetId::new_v4().to_string(),
                path: "textures/contradict.png".to_string(),
                kind: "texture".to_string(),
                ai_provenance: ProvenanceAiDetails {
                    origin: origin.to_string(),
                    ai_generated: true,
                    human_authored: true,
                    provider: None,
                    model: None,
                    prompt_hash: None,
                    human_authored_ratio: 1.0,
                    human_edits: Vec::new(),
                    disclose_steam: false,
                },
            };
            assert!(build_provenance_manifest(&[bad_rec]).is_err());
        }

        let ai_false_err = ProvenanceAssetRecord::from_asset_meta(
            AssetId::new_v4(),
            "textures/ai_false.png",
            "texture",
            Some(&AiProvenance {
                origin: "ai_generated".to_string(),
                ai_generated: Some(false),
                human_authored_ratio: Some(0.0),
                ..Default::default()
            }),
        )
        .unwrap_err();
        assert!(ai_false_err.contains("contradictory"), "{ai_false_err}");

        let bad_ai_rec = ProvenanceAssetRecord {
            asset_id: AssetId::new_v4().to_string(),
            path: "textures/ai_false.png".to_string(),
            kind: "texture".to_string(),
            ai_provenance: ProvenanceAiDetails {
                origin: "ai_generated".to_string(),
                ai_generated: false,
                human_authored: false,
                provider: None,
                model: None,
                prompt_hash: None,
                human_authored_ratio: 0.0,
                human_edits: Vec::new(),
                disclose_steam: false,
            },
        };
        assert!(build_provenance_manifest(&[bad_ai_rec]).is_err());
    }

    #[test]
    fn validate_orm_rejects_numbered_orm_stems_with_srgb_t5() {
        let mut srgb_only = BTreeMap::new();
        srgb_only.insert("color_space".to_string(), Value::from("srgb"));
        let srgb_meta = AssetMeta {
            schema_version: 1,
            asset_id: AssetId::new_v4(),
            kind: "texture".to_string(),
            source_hash: "deadbeef12345678".to_string(),
            import_settings: srgb_only,
            ai_provenance: None,
        };
        for bad_name in [
            "hero_orm_01.png.aether.meta",
            "hero_arm_02.png",
            "prop_mrao_2k.png",
            "hero_metallic_roughness_01.png",
        ] {
            assert!(
                validate_orm_meta(&srgb_meta, bad_name).is_err(),
                "expected Err for {bad_name}"
            );
        }
        assert!(validate_orm_meta(&srgb_meta, "storm_albedo_01.png").is_ok());
        assert!(validate_orm_meta(&srgb_meta, "warm_albedo_01.png").is_ok());
    }

    #[test]
    fn cook_mesh_lods_fallback_preserves_requested_ratio_t5() {
        let (pos, nrm, uv, idx) = make_uv_sphere_split(12, 18);
        let ratios = [1.0, 0.75, 0.50, 0.25, 0.25];
        let lods = cook_mesh_lods(&pos, &nrm, &uv, &idx, &ratios);
        assert_eq!(lods.len(), ratios.len());
        for (lod, expected_r) in lods.iter().zip(ratios.iter()) {
            assert!(
                (lod.ratio - expected_r).abs() < 1e-6,
                "expected ratio={expected_r}, got {}",
                lod.ratio
            );
        }
    }
}
