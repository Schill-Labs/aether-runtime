//! Texture block codecs for the cook and the player: BC1/BC4/BC5/BC7 and ASTC LDR encoders,
//! matching decoders, and the cooked mip-chain container.
//!
//! * `bc7`: all-mode decoder and a multi-mode encoder (modes 1, 3, 5, 6, 7) with quality presets.
//! * `astc`: ASTC LDR single-partition encoder (4x4 to 12x12 footprints) and decoder.
//! * Two-channel BC5 (and its ASTC luminance+alpha twin) carry tangent-space normals; the
//!   decoders rebuild Z, so the shaders still see a full RGB normal.
//!
//! Everything here is deterministic: the same input and settings give the same bytes.

#![allow(
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::chunks_exact_to_as_chunks,
    clippy::should_implement_trait,
    clippy::type_complexity
)]

pub mod astc;
pub mod bc7;
mod bc7_tables;
pub mod etc2;
pub mod testimg;

use std::borrow::Cow;

/// Bump when any encoder output changes. The cook folds it into its cache keys so cached
/// textures from an older encoder are never reused.
pub const ENCODER_VERSION: &str = "tex-codec/3";

/// Encoder effort. Fast skips the extra BC7 modes unless a block is clearly bad; Slow tries
/// everything on every block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TexQuality {
    Fast,
    #[default]
    Normal,
    Slow,
}

impl TexQuality {
    pub fn name(self) -> &'static str {
        match self {
            TexQuality::Fast => "fast",
            TexQuality::Normal => "normal",
            TexQuality::Slow => "slow",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "fast" => Some(TexQuality::Fast),
            "normal" => Some(TexQuality::Normal),
            "slow" => Some(TexQuality::Slow),
            _ => None,
        }
    }
}

/// A cooked texture block format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TexFormat {
    Bc1,
    Bc4,
    /// Two channels (RG): tangent-space normals. Z is rebuilt on decode.
    Bc5,
    Bc7,
    /// ASTC LDR colour (RGBA).
    Astc { bx: u8, by: u8 },
    /// ASTC normal map: X in luminance, Y in alpha (CEM 4). Z is rebuilt on decode.
    AstcNormal { bx: u8, by: u8 },
    /// ETC2 RGB8 (GLES 3 class devices).
    Etc2Rgb,
    /// ETC2 RGBA8: EAC alpha plus ETC2 RGB.
    Etc2Rgba,
    /// EAC R11, one channel.
    EacR,
    /// EAC RG11, two channels: tangent-space normals with Z rebuilt on decode.
    EacRg,
}

impl TexFormat {
    /// File extension used for the pak entry.
    pub fn ext(self) -> String {
        match self {
            TexFormat::Bc1 => "bc1".into(),
            TexFormat::Bc4 => "bc4".into(),
            TexFormat::Bc5 => "bc5".into(),
            TexFormat::Bc7 => "bc7".into(),
            TexFormat::Astc { bx, by } => format!("astc{bx}x{by}"),
            TexFormat::AstcNormal { bx, by } => format!("astc{bx}x{by}n"),
            TexFormat::Etc2Rgb => "etc2rgb".into(),
            TexFormat::Etc2Rgba => "etc2rgba".into(),
            TexFormat::EacR => "eacr".into(),
            TexFormat::EacRg => "eacrg".into(),
        }
    }

    pub fn from_ext(ext: &str) -> Option<Self> {
        match ext {
            "bc1" => Some(TexFormat::Bc1),
            "bc4" => Some(TexFormat::Bc4),
            "bc5" => Some(TexFormat::Bc5),
            "bc7" => Some(TexFormat::Bc7),
            "etc2rgb" => Some(TexFormat::Etc2Rgb),
            "etc2rgba" => Some(TexFormat::Etc2Rgba),
            "eacr" => Some(TexFormat::EacR),
            "eacrg" => Some(TexFormat::EacRg),
            _ => {
                let rest = ext.strip_prefix("astc")?;
                let (rest, normal) = match rest.strip_suffix('n') {
                    Some(r) => (r, true),
                    None => (rest, false),
                };
                let (a, b) = rest.split_once('x')?;
                let (bx, by): (u8, u8) = (a.parse().ok()?, b.parse().ok()?);
                if !(4..=12).contains(&bx) || !(4..=12).contains(&by) {
                    return None;
                }
                Some(if normal { TexFormat::AstcNormal { bx, by } } else { TexFormat::Astc { bx, by } })
            }
        }
    }

    /// Footprint of one block in texels.
    pub fn block_dims(self) -> (u32, u32) {
        match self {
            TexFormat::Astc { bx, by } | TexFormat::AstcNormal { bx, by } => (u32::from(bx), u32::from(by)),
            _ => (4, 4),
        }
    }

    pub fn block_bytes(self) -> usize {
        match self {
            TexFormat::Bc1 | TexFormat::Bc4 | TexFormat::Etc2Rgb | TexFormat::EacR => 8,
            _ => 16,
        }
    }

    /// Bytes of one `w x h` level.
    pub fn level_bytes(self, w: u32, h: u32) -> usize {
        let (bx, by) = self.block_dims();
        (w.max(1).div_ceil(bx) as usize) * (h.max(1).div_ceil(by) as usize) * self.block_bytes()
    }

    pub fn is_normal(self) -> bool {
        matches!(self, TexFormat::Bc5 | TexFormat::AstcNormal { .. } | TexFormat::EacRg)
    }
}

/// Encode one `w x h` RGBA8 level. Edge texels are clamped, so any size works.
pub fn encode_level(fmt: TexFormat, quality: TexQuality, w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    match fmt {
        TexFormat::Bc1 => crate::asset_cook::compress_rgba_to_bc1(w, h, rgba),
        TexFormat::Bc4 => encode_bc4_bc5(w, h, rgba, false),
        TexFormat::Bc5 => encode_bc4_bc5(w, h, rgba, true),
        TexFormat::Bc7 => bc7::encode_bc7(w, h, rgba, quality),
        TexFormat::Astc { bx, by } => astc::encode_astc(w, h, rgba, bx as usize, by as usize, astc::AstcKind::Rgba, quality),
        TexFormat::AstcNormal { bx, by } => astc::encode_astc(w, h, rgba, bx as usize, by as usize, astc::AstcKind::Normal, quality),
        TexFormat::Etc2Rgb => etc2::encode_etc2(w, h, rgba, etc2::EtcKind::Rgb),
        TexFormat::Etc2Rgba => etc2::encode_etc2(w, h, rgba, etc2::EtcKind::Rgba),
        TexFormat::EacR => etc2::encode_etc2(w, h, rgba, etc2::EtcKind::EacR),
        TexFormat::EacRg => etc2::encode_etc2(w, h, rgba, etc2::EtcKind::EacRg),
    }
}

/// Decode one level to RGBA8. Normal formats come back as `(x, y, z, 255)` with Z rebuilt.
pub fn decode_level(fmt: TexFormat, w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    match fmt {
        TexFormat::Bc1 => decode_bc1(w, h, data),
        TexFormat::Bc4 => decode_bc4(w, h, data),
        TexFormat::Bc5 => {
            let mut o = decode_bc5(w, h, data);
            reconstruct_normal_z(&mut o);
            o
        }
        TexFormat::Bc7 => bc7::decode_bc7(w, h, data),
        TexFormat::Astc { bx, by } => astc::decode_astc(w, h, bx as usize, by as usize, data),
        TexFormat::AstcNormal { bx, by } => {
            let mut o = astc::decode_astc(w, h, bx as usize, by as usize, data);
            for p in o.chunks_exact_mut(4) {
                // luminance (x) is in R=G=B, y in alpha
                p[1] = p[3];
            }
            reconstruct_normal_z(&mut o);
            o
        }
        TexFormat::Etc2Rgb => etc2::decode_etc2(w, h, data, etc2::EtcKind::Rgb),
        TexFormat::Etc2Rgba => etc2::decode_etc2(w, h, data, etc2::EtcKind::Rgba),
        TexFormat::EacR => etc2::decode_etc2(w, h, data, etc2::EtcKind::EacR),
        TexFormat::EacRg => {
            let mut o = etc2::decode_etc2(w, h, data, etc2::EtcKind::EacRg);
            reconstruct_normal_z(&mut o);
            o
        }
    }
}

/// Rebuild Z of a unit tangent-space normal from X (R) and Y (G); writes Z to B and 255 to A.
pub fn reconstruct_normal_z(rgba: &mut [u8]) {
    for p in rgba.chunks_exact_mut(4) {
        let x = f32::from(p[0]) / 127.5 - 1.0;
        let y = f32::from(p[1]) / 127.5 - 1.0;
        let z = (1.0 - x * x - y * y).max(0.0).sqrt();
        p[2] = ((z * 0.5 + 0.5) * 255.0 + 0.5) as u8;
        p[3] = 255;
    }
}

// ---------------------------------------------------------------------------------------------
// BC1 / BC4 / BC5
// ---------------------------------------------------------------------------------------------

fn rgb565(c: u16) -> [i32; 3] {
    let r = i32::from((c >> 11) & 31);
    let g = i32::from((c >> 5) & 63);
    let b = i32::from(c & 31);
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

fn for_each_block<const BYTES: usize>(w: u32, h: u32, data: &[u8], out: &mut [u8], mut f: impl FnMut(&[u8; BYTES], &mut [[u8; 4]; 16])) {
    let (w, h) = (w.max(1) as usize, h.max(1) as usize);
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    for by in 0..bh {
        for bx in 0..bw {
            let off = (by * bw + bx) * BYTES;
            let Some(s) = data.get(off..off + BYTES) else { continue };
            let mut raw = [0u8; BYTES];
            raw.copy_from_slice(s);
            let mut px = [[0u8; 4]; 16];
            f(&raw, &mut px);
            for y in 0..4 {
                let py = by * 4 + y;
                if py >= h {
                    break;
                }
                for x in 0..4 {
                    let pxl = bx * 4 + x;
                    if pxl >= w {
                        break;
                    }
                    let d = (py * w + pxl) * 4;
                    out[d..d + 4].copy_from_slice(&px[y * 4 + x]);
                }
            }
        }
    }
}

/// Decode BC1 to RGBA8 (the 3-colour mode's transparent entry decodes to transparent black).
pub fn decode_bc1(w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; (w.max(1) as usize) * (h.max(1) as usize) * 4];
    for_each_block::<8>(w, h, data, &mut out, |b, px| {
        let c0 = u16::from_le_bytes([b[0], b[1]]);
        let c1 = u16::from_le_bytes([b[2], b[3]]);
        let (e0, e1) = (rgb565(c0), rgb565(c1));
        let mut pal = [[0i32; 4]; 4];
        pal[0] = [e0[0], e0[1], e0[2], 255];
        pal[1] = [e1[0], e1[1], e1[2], 255];
        if c0 > c1 {
            for c in 0..3 {
                pal[2][c] = (2 * e0[c] + e1[c]) / 3;
                pal[3][c] = (e0[c] + 2 * e1[c]) / 3;
            }
            pal[2][3] = 255;
            pal[3][3] = 255;
        } else {
            for c in 0..3 {
                pal[2][c] = (e0[c] + e1[c]) / 2;
            }
            pal[2][3] = 255;
            pal[3] = [0, 0, 0, 0];
        }
        let idx = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
        for (i, p) in px.iter_mut().enumerate() {
            let k = ((idx >> (i * 2)) & 3) as usize;
            *p = [pal[k][0] as u8, pal[k][1] as u8, pal[k][2] as u8, pal[k][3] as u8];
        }
    });
    out
}

fn bc4_palette(r0: i32, r1: i32) -> [i32; 8] {
    let mut p = [0i32; 8];
    p[0] = r0;
    p[1] = r1;
    if r0 > r1 {
        for k in 1..7 {
            p[k + 1] = ((7 - k as i32) * r0 + k as i32 * r1) / 7;
        }
    } else {
        for k in 1..5 {
            p[k + 1] = ((5 - k as i32) * r0 + k as i32 * r1) / 5;
        }
        p[6] = 0;
        p[7] = 255;
    }
    p
}

fn decode_bc4_block(b: &[u8]) -> [u8; 16] {
    let pal = bc4_palette(i32::from(b[0]), i32::from(b[1]));
    let mut bits = 0u64;
    for (i, &v) in b[2..8].iter().enumerate() {
        bits |= u64::from(v) << (8 * i);
    }
    let mut out = [0u8; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = pal[((bits >> (3 * i)) & 7) as usize] as u8;
    }
    out
}

/// Decode BC4 to RGBA8 (value in R, G = B = 0, A = 255).
pub fn decode_bc4(w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; (w.max(1) as usize) * (h.max(1) as usize) * 4];
    for_each_block::<8>(w, h, data, &mut out, |b, px| {
        let r = decode_bc4_block(b);
        for i in 0..16 {
            px[i] = [r[i], 0, 0, 255];
        }
    });
    out
}

/// Decode BC5 to RGBA8 (R, G from the two channels, B = 0, A = 255).
pub fn decode_bc5(w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; (w.max(1) as usize) * (h.max(1) as usize) * 4];
    for_each_block::<16>(w, h, data, &mut out, |b, px| {
        let r = decode_bc4_block(&b[..8]);
        let g = decode_bc4_block(&b[8..]);
        for i in 0..16 {
            px[i] = [r[i], g[i], 0, 255];
        }
    });
    out
}

/// Encode one channel of 16 values into a BC4 block. Tries the 8-level mode (and, when the
/// block touches 0 or 255, the 6-level+extremes mode), refining the endpoints by least squares.
fn encode_bc4_block(v: &[u8; 16]) -> [u8; 8] {
    let (mut lo, mut hi) = (255i32, 0i32);
    for &x in v {
        lo = lo.min(i32::from(x));
        hi = hi.max(i32::from(x));
    }
    let assign = |pal: &[i32; 8]| -> (u32, [u8; 16]) {
        let mut idx = [0u8; 16];
        let mut err = 0u32;
        for (i, &x) in v.iter().enumerate() {
            let x = i32::from(x);
            let mut be = i32::MAX;
            for (k, &p) in pal.iter().enumerate() {
                let e = (x - p) * (x - p);
                if e < be {
                    be = e;
                    idx[i] = k as u8;
                }
            }
            err += be as u32;
        }
        (err, idx)
    };
    let mut best: (u32, i32, i32, [u8; 16]) = (u32::MAX, 0, 0, [0; 16]);
    let consider = |r0: i32, r1: i32, best: &mut (u32, i32, i32, [u8; 16])| {
        let pal = bc4_palette(r0, r1);
        let (e, idx) = assign(&pal);
        if e < best.0 {
            *best = (e, r0, r1, idx);
        }
    };
    if hi > lo {
        consider(hi, lo, &mut best);
        // Least-squares refinement of the 8-level endpoints.
        for _ in 0..2 {
            let (r0, r1, idx) = (best.1, best.2, best.3);
            if r0 <= r1 {
                break;
            }
            let (mut a00, mut a01, mut a11, mut b0, mut b1) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for (i, &x) in v.iter().enumerate() {
                let k = idx[i] as i32;
                // palette weight of r1 for index k
                let w1 = match k {
                    0 => 0.0,
                    1 => 1.0,
                    _ => (k - 1) as f32 / 7.0,
                };
                let w0 = 1.0 - w1;
                a00 += w0 * w0;
                a01 += w0 * w1;
                a11 += w1 * w1;
                b0 += w0 * f32::from(x);
                b1 += w1 * f32::from(x);
            }
            let det = a00 * a11 - a01 * a01;
            if det.abs() < 1e-4 {
                break;
            }
            let n0 = ((a11 * b0 - a01 * b1) / det).round().clamp(0.0, 255.0) as i32;
            let n1 = ((a00 * b1 - a01 * b0) / det).round().clamp(0.0, 255.0) as i32;
            if n0 > n1 {
                consider(n0, n1, &mut best);
            } else {
                break;
            }
        }
    }
    // 6-level mode: useful when the block contains exact 0 and/or 255.
    if lo == 0 || hi == 255 || hi == lo {
        let (mut slo, mut shi) = (255i32, 0i32);
        for &x in v {
            let x = i32::from(x);
            if x != 0 && x != 255 {
                slo = slo.min(x);
                shi = shi.max(x);
            }
        }
        if slo > shi {
            slo = 0;
            shi = 0;
        }
        consider(slo, shi, &mut best);
    }
    let (_, r0, r1, idx) = best;
    let mut out = [0u8; 8];
    out[0] = r0 as u8;
    out[1] = r1 as u8;
    let mut bits = 0u64;
    for (i, &k) in idx.iter().enumerate() {
        bits |= u64::from(k) << (3 * i);
    }
    out[2..8].copy_from_slice(&bits.to_le_bytes()[..6]);
    out
}

/// BC4 (one channel: R) or BC5 (R and G) encoder.
fn encode_bc4_bc5(w: u32, h: u32, rgba: &[u8], two: bool) -> Vec<u8> {
    let (w, h) = (w.max(1) as usize, h.max(1) as usize);
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    let per = if two { 16 } else { 8 };
    let mut out = vec![0u8; bw * bh * per];
    for by in 0..bh {
        for bx in 0..bw {
            let blk = bc7::gather_block(w, h, rgba, bx, by);
            let mut r = [0u8; 16];
            let mut g = [0u8; 16];
            for i in 0..16 {
                r[i] = blk[i][0];
                g[i] = blk[i][1];
            }
            let o = (by * bw + bx) * per;
            out[o..o + 8].copy_from_slice(&encode_bc4_block(&r));
            if two {
                out[o + 8..o + 16].copy_from_slice(&encode_bc4_block(&g));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Mip chain container
// ---------------------------------------------------------------------------------------------

/// Magic of the streaming-friendly container ("MIP2" little endian).
pub const MIP_BLOB_MAGIC: u32 = 0x3250_494D;

/// One row of a v2 mip table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MipEntry {
    pub width: u32,
    pub height: u32,
    /// Byte offset of the level's data from the start of the blob.
    pub offset: usize,
    pub len: usize,
}

/// Pack levels given largest first as `(width, height, bytes)`.
///
/// Layout (v2): `[magic u32][count u32]` then `count` table rows `[width u32][height u32][offset u32][len u32]`
/// and then the level data, all ordered smallest mip first. A runtime can read the header and
/// the tail of the entry to get the low mips on screen first, and the offsets let it slice any
/// level without walking the others.
pub fn pack_mip_blob(levels: &[(u32, u32, Cow<'_, [u8]>)]) -> Vec<u8> {
    let table_bytes = 8 + levels.len() * 16;
    let mut blob = Vec::with_capacity(table_bytes + levels.iter().map(|l| l.2.len()).sum::<usize>());
    blob.extend_from_slice(&MIP_BLOB_MAGIC.to_le_bytes());
    blob.extend_from_slice(&(levels.len() as u32).to_le_bytes());
    let mut offset = table_bytes;
    for (w, h, d) in levels.iter().rev() {
        blob.extend_from_slice(&w.to_le_bytes());
        blob.extend_from_slice(&h.to_le_bytes());
        blob.extend_from_slice(&(offset as u32).to_le_bytes());
        blob.extend_from_slice(&(d.len() as u32).to_le_bytes());
        offset += d.len();
    }
    for (_, _, d) in levels.iter().rev() {
        blob.extend_from_slice(d);
    }
    blob
}

/// Parse the v2 table of a blob (rows are smallest mip first). `None` for anything else or when
/// offsets and lengths do not tile the data exactly.
pub fn parse_mip_table(bytes: &[u8]) -> Option<Vec<MipEntry>> {
    if u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) != MIP_BLOB_MAGIC {
        return None;
    }
    let count = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    if count == 0 || count > 32 {
        return None;
    }
    let mut off = 8 + count * 16;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let r = bytes.get(8 + i * 16..8 + i * 16 + 16)?;
        let rd = |k: usize| u32::from_le_bytes(r[k..k + 4].try_into().unwrap());
        let e = MipEntry { width: rd(0), height: rd(4), offset: rd(8) as usize, len: rd(12) as usize };
        if e.offset != off {
            return None;
        }
        off = off.checked_add(e.len)?;
        out.push(e);
    }
    (off == bytes.len()).then_some(out)
}

/// Parse a mip blob into levels, largest first. Reads v2 and the older v1 form
/// (`[count][w][h][len][bytes]...` largest first). `None` unless the lengths add up exactly (so raw
/// single-level data is not mistaken for a blob).
pub fn parse_mip_blob(bytes: &[u8]) -> Option<Vec<(u32, u32, &[u8])>> {
    if let Some(table) = parse_mip_table(bytes) {
        return Some(table.iter().rev().map(|e| (e.width, e.height, &bytes[e.offset..e.offset + e.len])).collect());
    }
    let count = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    if count == 0 || count > 32 {
        return None;
    }
    let mut off = 4usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let hdr = bytes.get(off..off + 12)?;
        let w = u32::from_le_bytes(hdr[0..4].try_into().ok()?);
        let h = u32::from_le_bytes(hdr[4..8].try_into().ok()?);
        let len = u32::from_le_bytes(hdr[8..12].try_into().ok()?) as usize;
        off += 12;
        let d = bytes.get(off..off.checked_add(len)?)?;
        off += len;
        out.push((w, h, d));
    }
    (off == bytes.len()).then_some(out)
}

/// Decode level 0 of a cooked texture entry (mip blob) to `(width, height, rgba)`. `extent` is the
/// true size when the header's size was padded. `None` if `bytes` is not a mip blob of `fmt`.
pub fn decode_cooked_texture(fmt: TexFormat, bytes: &[u8], extent: Option<(u32, u32)>) -> Option<(u32, u32, Vec<u8>)> {
    let levels = parse_mip_blob(bytes)?;
    let (hw, hh, data) = levels[0];
    if data.len() != fmt.level_bytes(hw, hh) {
        return None;
    }
    let (w, h) = match extent {
        Some((w, h)) if w >= 1 && h >= 1 && fmt.level_bytes(w, h) == data.len() => (w, h),
        _ => (hw, hh),
    };
    Some((w, h, decode_level(fmt, w, h, data)))
}

#[cfg(test)]
mod tests;
