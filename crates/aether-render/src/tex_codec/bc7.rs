//! BC7 (BPTC): a decoder for all eight modes and a multi-mode encoder (modes 1, 3, 5, 6, 7).
//!
//! The encoder is allocation free per block. Every block first gets a cheap mode-6 fit; the
//! partitioned modes (1, 3, 7) and the separate-alpha mode 5 only run when the quality preset
//! asks for them and the mode-6 error is above the preset's threshold. The partition search is
//! pruned: a 2-means split of the block gives an ideal 16-bit subset mask and only the
//! partitions closest to it are encoded in full.

use super::bc7_tables::{G_BC7_ANCHOR_SECOND, G_BC7_ANCHOR_THIRD_1, G_BC7_ANCHOR_THIRD_2, G_BC7_PARTITION2, G_BC7_PARTITION3};
use super::TexQuality;

const W2: [i32; 4] = [0, 21, 43, 64];
const W3: [i32; 8] = [0, 9, 18, 27, 37, 46, 55, 64];
const W4: [i32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

#[derive(Clone, Copy)]
struct ModeInfo {
    subsets: u8,
    part_bits: u8,
    rot_bits: u8,
    idxsel_bits: u8,
    cbits: u8,
    abits: u8,
    /// 0 none, 1 unique per endpoint, 2 shared per subset
    pmode: u8,
    ibits: u8,
    ibits2: u8,
}

const fn mi(subsets: u8, part_bits: u8, rot_bits: u8, idxsel_bits: u8, cbits: u8, abits: u8, pmode: u8, ibits: u8, ibits2: u8) -> ModeInfo {
    ModeInfo { subsets, part_bits, rot_bits, idxsel_bits, cbits, abits, pmode, ibits, ibits2 }
}

const MODES: [ModeInfo; 8] = [
    mi(3, 4, 0, 0, 4, 0, 1, 3, 0),
    mi(2, 6, 0, 0, 6, 0, 2, 3, 0),
    mi(3, 6, 0, 0, 5, 0, 0, 2, 0),
    mi(2, 6, 0, 0, 7, 0, 1, 2, 0),
    mi(1, 0, 2, 1, 5, 6, 0, 2, 3),
    mi(1, 0, 2, 0, 7, 8, 0, 2, 2),
    mi(1, 0, 0, 0, 7, 7, 1, 4, 0),
    mi(2, 6, 0, 0, 5, 5, 1, 2, 0),
];

#[inline]
fn weights(bits: u8) -> &'static [i32] {
    match bits {
        2 => &W2,
        3 => &W3,
        _ => &W4,
    }
}

#[inline]
fn interp(e0: i32, e1: i32, w: i32) -> i32 {
    ((64 - w) * e0 + w * e1 + 32) >> 6
}

/// Expand a stored endpoint value (`bits` wide, optional extra low p-bit) to 8 bits.
#[inline]
fn expand(stored: u32, p: Option<u32>, bits: u32) -> i32 {
    let (v, b) = match p {
        Some(pb) => ((stored << 1) | pb, bits + 1),
        None => (stored, bits),
    };
    ((v << (8 - b)) | (v >> (2 * b - 8))) as i32
}

#[inline]
fn subset_of(mode: usize, part: usize, i: usize) -> usize {
    match MODES[mode].subsets {
        1 => 0,
        2 => G_BC7_PARTITION2[part * 16 + i] as usize,
        _ => G_BC7_PARTITION3[part * 16 + i] as usize,
    }
}

/// Anchor texel of a subset (its index loses the top bit).
#[inline]
fn anchor_of(mode: usize, part: usize, subset: usize) -> usize {
    match (MODES[mode].subsets, subset) {
        (_, 0) => 0,
        (2, _) => G_BC7_ANCHOR_SECOND[part] as usize,
        (_, 1) => G_BC7_ANCHOR_THIRD_1[part] as usize,
        _ => G_BC7_ANCHOR_THIRD_2[part] as usize,
    }
}

// ---------------------------------------------------------------------------------------------
// Decoder (all modes)
// ---------------------------------------------------------------------------------------------

struct Bits {
    v: u128,
    pos: u32,
}

impl Bits {
    #[inline]
    fn read(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let r = ((self.v >> self.pos) & ((1u128 << n) - 1)) as u32;
        self.pos += n;
        r
    }
}

/// Decode one BC7 block to 16 RGBA texels (row-major). Reserved mode 8 decodes to transparent black.
pub fn decode_bc7_block(block: &[u8; 16]) -> [[u8; 4]; 16] {
    let mut out = [[0u8; 4]; 16];
    let v = u128::from_le_bytes(*block);
    let mode = (v as u8).trailing_zeros() as usize;
    if mode >= 8 {
        return out;
    }
    let m = MODES[mode];
    let ns = m.subsets as usize;
    let mut br = Bits { v, pos: mode as u32 + 1 };
    let part = br.read(u32::from(m.part_bits)) as usize;
    let rot = br.read(u32::from(m.rot_bits));
    let idxsel = br.read(u32::from(m.idxsel_bits));
    let mut ep = [[0u32; 4]; 6];
    for c in 0..3 {
        for e in ep.iter_mut().take(ns * 2) {
            e[c] = br.read(u32::from(m.cbits));
        }
    }
    if m.abits > 0 {
        for e in ep.iter_mut().take(ns * 2) {
            e[3] = br.read(u32::from(m.abits));
        }
    }
    let mut pb = [0u32; 6];
    match m.pmode {
        1 => {
            for p in pb.iter_mut().take(ns * 2) {
                *p = br.read(1);
            }
        }
        2 => {
            for s in 0..ns {
                let p = br.read(1);
                pb[s * 2] = p;
                pb[s * 2 + 1] = p;
            }
        }
        _ => {}
    }
    let mut full = [[0i32; 4]; 6];
    for e in 0..ns * 2 {
        for c in 0..4 {
            let bits = if c < 3 { u32::from(m.cbits) } else { u32::from(m.abits) };
            full[e][c] = if bits == 0 {
                255
            } else {
                expand(ep[e][c], (m.pmode != 0).then_some(pb[e]), bits)
            };
        }
    }
    let is_anchor = |i: usize| -> bool { (0..ns).any(|s| anchor_of(mode, part, s) == i) };
    let mut idx = [0usize; 16];
    let mut idx2 = [0usize; 16];
    for (i, slot) in idx.iter_mut().enumerate() {
        let bits = u32::from(m.ibits) - u32::from(is_anchor(i));
        *slot = br.read(bits) as usize;
    }
    if m.ibits2 > 0 {
        for (i, slot) in idx2.iter_mut().enumerate() {
            let bits = u32::from(m.ibits2) - u32::from(i == 0);
            *slot = br.read(bits) as usize;
        }
    }
    for i in 0..16 {
        let s = subset_of(mode, part, i);
        let (e0, e1) = (&full[s * 2], &full[s * 2 + 1]);
        let (ci, cbits_i, ai, abits_i) = if m.ibits2 == 0 {
            (idx[i], m.ibits, idx[i], m.ibits)
        } else if idxsel == 0 {
            (idx[i], m.ibits, idx2[i], m.ibits2)
        } else {
            (idx2[i], m.ibits2, idx[i], m.ibits)
        };
        let cw = weights(cbits_i)[ci];
        let aw = weights(abits_i)[ai];
        let mut px = [
            interp(e0[0], e1[0], cw),
            interp(e0[1], e1[1], cw),
            interp(e0[2], e1[2], cw),
            if m.abits == 0 { 255 } else { interp(e0[3], e1[3], aw) },
        ];
        match rot {
            1 => px.swap(0, 3),
            2 => px.swap(1, 3),
            3 => px.swap(2, 3),
            _ => {}
        }
        out[i] = [px[0] as u8, px[1] as u8, px[2] as u8, px[3] as u8];
    }
    out
}

/// Decode a whole BC7 image (`w * h * 4` RGBA bytes).
pub fn decode_bc7(w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    let bw = w.max(1).div_ceil(4) as usize;
    let bh = h.max(1).div_ceil(4) as usize;
    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    for by in 0..bh {
        for bx in 0..bw {
            let off = (by * bw + bx) * 16;
            let Some(src) = data.get(off..off + 16) else { continue };
            let mut raw = [0u8; 16];
            raw.copy_from_slice(src);
            let px = decode_bc7_block(&raw);
            for py in 0..4 {
                let y = by * 4 + py;
                if y >= h as usize {
                    break;
                }
                for pxi in 0..4 {
                    let x = bx * 4 + pxi;
                    if x >= w as usize {
                        break;
                    }
                    let d = (y * w as usize + x) * 4;
                    out[d..d + 4].copy_from_slice(&px[py * 4 + pxi]);
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Encoder
// ---------------------------------------------------------------------------------------------

type Px = [i32; 4];

/// A fully specified block: everything needed to pack the 128 bits.
#[derive(Clone, Copy)]
struct Cand {
    err: u32,
    mode: u8,
    part: u8,
    rot: u8,
    ep: [[u8; 4]; 6],
    p: [u8; 6],
    idx: [u8; 16],
    idx2: [u8; 16],
}

impl Cand {
    const NONE: Cand = Cand { err: u32::MAX, mode: 6, part: 0, rot: 0, ep: [[0; 4]; 6], p: [0; 6], idx: [0; 16], idx2: [0; 16] };

    fn pack(&self) -> [u8; 16] {
        let mode = self.mode as usize;
        let m = MODES[mode];
        let ns = m.subsets as usize;
        let mut v: u128 = 0;
        let mut pos = 0u32;
        let mut put = |val: u32, n: u32| {
            if n > 0 {
                v |= (u128::from(val) & ((1u128 << n) - 1)) << pos;
                pos += n;
            }
        };
        put(1 << mode, mode as u32 + 1);
        put(u32::from(self.part), u32::from(m.part_bits));
        put(u32::from(self.rot), u32::from(m.rot_bits));
        put(0, u32::from(m.idxsel_bits));
        for c in 0..3 {
            for e in 0..ns * 2 {
                put(u32::from(self.ep[e][c]), u32::from(m.cbits));
            }
        }
        if m.abits > 0 {
            for e in 0..ns * 2 {
                put(u32::from(self.ep[e][3]), u32::from(m.abits));
            }
        }
        match m.pmode {
            1 => (0..ns * 2).for_each(|e| put(u32::from(self.p[e]), 1)),
            2 => (0..ns).for_each(|s| put(u32::from(self.p[s * 2]), 1)),
            _ => {}
        }
        for i in 0..16 {
            let anchor = (0..ns).any(|s| anchor_of(mode, self.part as usize, s) == i);
            put(u32::from(self.idx[i]), u32::from(m.ibits) - u32::from(anchor));
        }
        if m.ibits2 > 0 {
            for i in 0..16 {
                put(u32::from(self.idx2[i]), u32::from(m.ibits2) - u32::from(i == 0));
            }
        }
        debug_assert_eq!(pos, 128);
        v.to_le_bytes()
    }
}

/// Endpoint precision of one encoding mode.
#[derive(Clone, Copy)]
struct Cfg {
    cbits: u32,
    abits: u32,
    /// 0 none, 1 unique, 2 shared
    pmode: u8,
    nch: usize,
    ibits: u8,
}

fn cfg_of(mode: usize) -> Cfg {
    let m = MODES[mode];
    Cfg { cbits: u32::from(m.cbits), abits: u32::from(m.abits), pmode: m.pmode, nch: if m.abits > 0 { 4 } else { 3 }, ibits: m.ibits }
}

/// Fit two float endpoints to `px` (principal axis of the cloud, then least squares).
fn fit_endpoints(px: &[Px], nch: usize, ibits: u8, refine: u32) -> ([f32; 4], [f32; 4]) {
    let n = px.len();
    if n == 0 {
        return ([0.0; 4], [0.0; 4]);
    }
    let mut mean = [0.0f32; 4];
    let mut lo = [255i32; 4];
    let mut hi = [0i32; 4];
    for p in px {
        for c in 0..nch {
            mean[c] += p[c] as f32;
            lo[c] = lo[c].min(p[c]);
            hi[c] = hi[c].max(p[c]);
        }
    }
    let inv_n = 1.0 / n as f32;
    for m in &mut mean {
        *m *= inv_n;
    }
    let mut flat = true;
    for c in 0..nch {
        if lo[c] != hi[c] {
            flat = false;
        }
    }
    if flat {
        let mut e = [0.0f32; 4];
        for c in 0..nch {
            e[c] = lo[c] as f32;
        }
        return (e, e);
    }
    // Covariance and power iteration.
    let mut cov = [[0.0f32; 4]; 4];
    for p in px {
        let mut d = [0.0f32; 4];
        for c in 0..nch {
            d[c] = p[c] as f32 - mean[c];
        }
        for a in 0..nch {
            for b in a..nch {
                cov[a][b] += d[a] * d[b];
            }
        }
    }
    for a in 0..nch {
        for b in 0..a {
            cov[a][b] = cov[b][a];
        }
    }
    let mut axis = [0.0f32; 4];
    for c in 0..nch {
        axis[c] = (hi[c] - lo[c]) as f32 + 0.01 * (c as f32 + 1.0);
    }
    for _ in 0..4 {
        let mut nv = [0.0f32; 4];
        for a in 0..nch {
            for b in 0..nch {
                nv[a] += cov[a][b] * axis[b];
            }
        }
        let len = nv.iter().map(|x| x * x).sum::<f32>().sqrt();
        if len < 1e-6 {
            break;
        }
        let il = 1.0 / len;
        for c in 0..nch {
            axis[c] = nv[c] * il;
        }
    }
    let mut tmin = f32::INFINITY;
    let mut tmax = f32::NEG_INFINITY;
    for p in px {
        let mut t = 0.0;
        for c in 0..nch {
            t += (p[c] as f32 - mean[c]) * axis[c];
        }
        tmin = tmin.min(t);
        tmax = tmax.max(t);
    }
    let mut e0 = [0.0f32; 4];
    let mut e1 = [0.0f32; 4];
    for c in 0..nch {
        e0[c] = (mean[c] + axis[c] * tmin).clamp(0.0, 255.0);
        e1[c] = (mean[c] + axis[c] * tmax).clamp(0.0, 255.0);
    }
    // Least-squares refinement using the quantised index of each texel.
    let levels = (1usize << ibits) - 1;
    let w = weights(ibits);
    for _ in 0..refine {
        let mut dir = [0.0f32; 4];
        let mut den = 0.0f32;
        for c in 0..nch {
            dir[c] = e1[c] - e0[c];
            den += dir[c] * dir[c];
        }
        if den < 1e-3 {
            break;
        }
        let inv = 1.0 / den;
        let (mut a00, mut a01, mut a11) = (0.0f32, 0.0f32, 0.0f32);
        let mut b0 = [0.0f32; 4];
        let mut b1 = [0.0f32; 4];
        for p in px {
            let mut t = 0.0;
            for c in 0..nch {
                t += (p[c] as f32 - e0[c]) * dir[c];
            }
            let t = (t * inv).clamp(0.0, 1.0);
            let k = ((t * levels as f32 + 0.5) as usize).min(levels);
            let w1 = w[k] as f32 * (1.0 / 64.0);
            let w0 = 1.0 - w1;
            a00 += w0 * w0;
            a01 += w0 * w1;
            a11 += w1 * w1;
            for c in 0..nch {
                let v = p[c] as f32;
                b0[c] += w0 * v;
                b1[c] += w1 * v;
            }
        }
        let det = a00 * a11 - a01 * a01;
        if det.abs() < 1e-4 {
            break;
        }
        let id = 1.0 / det;
        for c in 0..nch {
            e0[c] = ((a11 * b0[c] - a01 * b1[c]) * id).clamp(0.0, 255.0);
            e1[c] = ((a00 * b1[c] - a01 * b0[c]) * id).clamp(0.0, 255.0);
        }
    }
    (e0, e1)
}

/// Endpoint fit shared with the ASTC encoder.
pub(super) fn fit_endpoints_pub(px: &[Px], nch: usize, ibits: u8, refine: u32) -> ([f32; 4], [f32; 4]) {
    fit_endpoints(px, nch, ibits, refine)
}

/// Nearest stored value for target `v` (0..255) at `bits` of storage plus an optional p-bit.
#[inline]
fn quant_channel(v: f32, bits: u32, p: Option<u32>) -> (u8, i32) {
    let eff_bits = bits + u32::from(p.is_some());
    let maxs = (1u32 << bits) - 1;
    let scale = ((1u32 << eff_bits) - 1) as f32 / 255.0;
    let eff = v * scale;
    let guess = match p {
        Some(pb) => ((eff - pb as f32) * 0.5 + 0.5).max(0.0) as u32,
        None => (eff + 0.5).max(0.0) as u32,
    }
    .min(maxs);
    let mut best = (guess, i32::MAX);
    let lo = guess.saturating_sub(1);
    let hi = (guess + 1).min(maxs);
    for s in lo..=hi {
        let d = (expand(s, p, bits) as f32 - v).abs() as i32;
        if d < best.1 {
            best = (s, d);
        }
    }
    (best.0 as u8, expand(best.0, p, bits))
}

fn quant_endpoint(e: &[f32; 4], cfg: Cfg, p: u32) -> ([u8; 4], [i32; 4], f32) {
    if cfg.cbits == 7 && cfg.abits == 7 && cfg.pmode == 1 {
        // Mode 6: 7 bits plus the p-bit is a full 8-bit value, so the nearest value with the
        // right parity is a rounded halving.
        let mut st = [0u8; 4];
        let mut full = [0i32; 4];
        let mut err = 0.0f32;
        for c in 0..4 {
            let v = e[c].round().clamp(0.0, 255.0) as u32;
            let s = ((v.saturating_sub(p) + 1) >> 1).min(127) as i32;
            st[c] = s as u8;
            full[c] = (s << 1) | p as i32;
            let d = full[c] as f32 - e[c];
            err += d * d;
        }
        return (st, full, err);
    }
    let mut st = [0u8; 4];
    let mut full = [255i32; 4];
    let mut err = 0.0f32;
    let pb = (cfg.pmode != 0).then_some(p);
    for c in 0..cfg.nch {
        let bits = if c < 3 { cfg.cbits } else { cfg.abits };
        let (s, f) = quant_channel(e[c], bits, pb);
        st[c] = s;
        full[c] = f;
        let d = f as f32 - e[c];
        err += d * d;
    }
    (st, full, err)
}

struct SubsetFit {
    err: u32,
    ep: [[u8; 4]; 2],
    p: [u8; 2],
    /// indices of the subset's texels, in the order they were gathered
    idx: [u8; 16],
}

/// Encode the gathered texels of one subset under `cfg`. `full_p` tries every p-bit
/// combination (exact), otherwise the p-bits are picked from the endpoint rounding error alone.
fn encode_subset(px: &[Px], cfg: Cfg, refine: u32, full_p: bool) -> SubsetFit {
    let (f0, f1) = fit_endpoints(px, cfg.nch, cfg.ibits, refine);
    let combos: &[(u32, u32)] = match (cfg.pmode, full_p) {
        (0, _) => &[(0, 0)],
        (1, true) => &[(0, 0), (0, 1), (1, 0), (1, 1)],
        (2, true) => &[(0, 0), (1, 1)],
        _ => &[],
    };
    let mut best = SubsetFit { err: u32::MAX, ep: [[0; 4]; 2], p: [0; 2], idx: [0; 16] };
    let mut try_combo = |p0: u32, p1: u32| {
        let (s0, q0, _) = quant_endpoint(&f0, cfg, p0);
        let (s1, q1, _) = quant_endpoint(&f1, cfg, p1);
        let (err, idx) = assign_indices(px, &q0, &q1, cfg, best.err);
        if err < best.err {
            best = SubsetFit { err, ep: [s0, s1], p: [p0 as u8, p1 as u8], idx };
        }
    };
    if combos.is_empty() {
        // Heuristic p-bit choice: whichever parity rounds the float endpoint closer.
        let pick = |f: &[f32; 4]| {
            let e0 = quant_endpoint(f, cfg, 0).2;
            let e1 = quant_endpoint(f, cfg, 1).2;
            u32::from(e1 < e0)
        };
        let (p0, p1) = if cfg.pmode == 2 {
            let a = quant_endpoint(&f0, cfg, 0).2 + quant_endpoint(&f1, cfg, 0).2;
            let b = quant_endpoint(&f0, cfg, 1).2 + quant_endpoint(&f1, cfg, 1).2;
            let p = u32::from(b < a);
            (p, p)
        } else {
            (pick(&f0), pick(&f1))
        };
        try_combo(p0, p1);
    } else {
        for &(p0, p1) in combos {
            try_combo(p0, p1);
        }
    }
    best
}

/// 16-level (mode 6) index assignment: project each texel on the palette line, then look at the
/// guessed entry and its two neighbours.
fn assign16(px: &[Px], q0: &[i32; 4], q1: &[i32; 4], bail: u32) -> (u32, [u8; 16]) {
    let d = [q1[0] - q0[0], q1[1] - q0[1], q1[2] - q0[2], q1[3] - q0[3]];
    let mut pal = [[0i32; 4]; 16];
    for (k, entry) in pal.iter_mut().enumerate() {
        let w = W4[k];
        for c in 0..4 {
            entry[c] = (q0[c] * 64 + 32 + w * d[c]) >> 6;
        }
    }
    let al2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2] + d[3] * d[3];
    let scale = if al2 == 0 { 0.0 } else { 15.0 / al2 as f32 };
    // A short palette line rounds to few distinct integer entries, so the best entry can sit
    // further from the projection guess: widen the window there.
    let win = if al2 < 32 * 32 { 2 } else { 1 };
    let mut idx = [0u8; 16];
    let mut total = 0u32;
    for (i, p) in px.iter().enumerate() {
        let g = if al2 == 0 {
            0
        } else {
            let dot = (p[0] - q0[0]) * d[0] + (p[1] - q0[1]) * d[1] + (p[2] - q0[2]) * d[2] + (p[3] - q0[3]) * d[3];
            ((dot as f32 * scale + 0.5).floor() as i32).clamp(0, 15) as usize
        };
        let (klo, khi) = if al2 == 0 { (0, 0) } else { (g.saturating_sub(win), (g + win).min(15)) };
        let mut be = u32::MAX;
        let mut bk = 0u8;
        for (k, pe) in pal.iter().enumerate().take(khi + 1).skip(klo) {
            let (a, b, c, e) = (p[0] - pe[0], p[1] - pe[1], p[2] - pe[2], p[3] - pe[3]);
            let err = (a * a + b * b + c * c + e * e) as u32;
            if err < be {
                be = err;
                bk = k as u8;
            }
        }
        idx[i] = bk;
        total += be;
        if total >= bail {
            return (u32::MAX, idx);
        }
    }
    (total, idx)
}

/// Pick the nearest palette entry for every texel. Returns the summed squared error and the indices.
fn assign_indices(px: &[Px], q0: &[i32; 4], q1: &[i32; 4], cfg: Cfg, bail: u32) -> (u32, [u8; 16]) {
    if cfg.ibits == 4 && cfg.nch == 4 {
        return assign16(px, q0, q1, bail);
    }
    let w = weights(cfg.ibits as u8);
    let n = w.len();
    let mut pal = [[0i32; 4]; 16];
    for k in 0..n {
        for c in 0..4 {
            pal[k][c] = if c < cfg.nch { interp(q0[c], q1[c], w[k]) } else { 255 };
        }
    }
    let mut idx = [0u8; 16];
    let mut total = 0u32;
    if n <= 8 {
        for (i, p) in px.iter().enumerate() {
            let mut be = u32::MAX;
            let mut bk = 0u8;
            for (k, pe) in pal.iter().enumerate().take(n) {
                let mut e = 0i32;
                for c in 0..cfg.nch {
                    let d = p[c] - pe[c];
                    e += d * d;
                }
                if (e as u32) < be {
                    be = e as u32;
                    bk = k as u8;
                }
            }
            idx[i] = bk;
            total += be;
            if total >= bail {
                return (u32::MAX, idx);
            }
        }
    } else {
        let mut ax = [0i32; 4];
        let mut al2 = 0i64;
        for c in 0..cfg.nch {
            ax[c] = q1[c] - q0[c];
            al2 += i64::from(ax[c]) * i64::from(ax[c]);
        }
        for (i, p) in px.iter().enumerate() {
            let (klo, khi) = if al2 == 0 {
                (0usize, 0usize)
            } else {
                let mut dot = 0i64;
                for c in 0..cfg.nch {
                    dot += i64::from(p[c] - q0[c]) * i64::from(ax[c]);
                }
                let g = ((dot * 15 + al2 / 2).div_euclid(al2)).clamp(0, 15) as usize;
                (g.saturating_sub(1), (g + 1).min(15))
            };
            let mut be = u32::MAX;
            let mut bk = 0u8;
            for (k, pe) in pal.iter().enumerate().take(khi + 1).skip(klo) {
                let mut e = 0i32;
                for c in 0..cfg.nch {
                    let d = p[c] - pe[c];
                    e += d * d;
                }
                if (e as u32) < be {
                    be = e as u32;
                    bk = k as u8;
                }
            }
            idx[i] = bk;
            total += be;
            if total >= bail {
                return (u32::MAX, idx);
            }
        }
    }
    (total, idx)
}

/// Make the anchor index's top bit zero by swapping the endpoints when needed.
fn fix_anchor(sf: &mut SubsetFit, anchor_pos: usize, n: usize, ibits: u8) {
    let half = 1u8 << (ibits - 1);
    if sf.idx[anchor_pos] >= half {
        sf.ep.swap(0, 1);
        sf.p.swap(0, 1);
        let top = (1u8 << ibits) - 1;
        for k in sf.idx.iter_mut().take(n) {
            *k = top - *k;
        }
    }
}

struct Preset {
    /// block SSE above which the extra modes are considered
    thresh: u32,
    /// partitions (best first) tried per partitioned mode
    parts: usize,
    /// p-bit combinations mode 6 may evaluate (1..=4, best endpoint rounding first)
    p_combos: usize,
    /// blocks whose mode-6 error is at most this are near-lossless: evaluate every p-bit combo
    exact_below: u32,
    /// two-subset modes run only when their predicted error is below `gate` times the mode-6 error
    gate: f32,
    /// largest distance (in texels) between the block's own split and the nearest partition
    max_dist: u16,
    part_full_p: bool,
    refine: u32,
    lsq_passes: u32,
    rotations: bool,
    mode5_opaque: bool,
    mode7_opaque: bool,
}

fn preset(q: TexQuality) -> Preset {
    match q {
        TexQuality::Fast => Preset { thresh: 16 * 64, parts: 1, p_combos: 4, exact_below: 16 * 3, gate: 0.6, max_dist: 1, part_full_p: false, refine: 1, lsq_passes: 2, rotations: false, mode5_opaque: false, mode7_opaque: false },
        TexQuality::Normal => Preset { thresh: 16 * 24, parts: 2, p_combos: 4, exact_below: 16 * 6, gate: 0.7, max_dist: 2, part_full_p: false, refine: 2, lsq_passes: 2, rotations: false, mode5_opaque: false, mode7_opaque: false },
        TexQuality::Slow => Preset { thresh: 0, parts: 10, p_combos: 4, exact_below: u32::MAX, gate: f32::INFINITY, max_dist: 16, part_full_p: true, refine: 3, lsq_passes: 2, rotations: true, mode5_opaque: true, mode7_opaque: true },
    }
}

/// Mode-6 endpoints: extreme texels along the bounding-box diagonal, then two least-squares passes.
fn mode6_endpoints(px: &[Px; 16], passes: u32) -> ([f32; 4], [f32; 4]) {
    let mut min_v = [255.0f32; 4];
    let mut max_v = [0.0f32; 4];
    for p in px {
        for c in 0..4 {
            let f = p[c] as f32;
            min_v[c] = min_v[c].min(f);
            max_v[c] = max_v[c].max(f);
        }
    }
    let mut axis = [0.0f32; 4];
    let mut axis_len2 = 0.0f32;
    for c in 0..4 {
        axis[c] = max_v[c] - min_v[c];
        axis_len2 += axis[c] * axis[c];
    }
    let mut e0 = min_v;
    let mut e1 = max_v;
    if axis_len2 > 1.0 {
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut lo_i, mut hi_i) = (0usize, 0usize);
        for (i, p) in px.iter().enumerate() {
            let proj = (p[0] as f32 - min_v[0]) * axis[0]
                + (p[1] as f32 - min_v[1]) * axis[1]
                + (p[2] as f32 - min_v[2]) * axis[2]
                + (p[3] as f32 - min_v[3]) * axis[3];
            if proj < lo {
                lo = proj;
                lo_i = i;
            }
            if proj > hi {
                hi = proj;
                hi_i = i;
            }
        }
        for c in 0..4 {
            e0[c] = px[lo_i][c] as f32;
            e1[c] = px[hi_i][c] as f32;
        }
    }
    for _ in 0..passes {
        let dir = [e1[0] - e0[0], e1[1] - e0[1], e1[2] - e0[2], e1[3] - e0[3]];
        let denom = dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2] + dir[3] * dir[3];
        if denom < 1e-4 {
            break;
        }
        let inv = 1.0 / denom;
        let (mut a00, mut a01, mut a11) = (0.0f32, 0.0f32, 0.0f32);
        let mut b0 = [0.0f32; 4];
        let mut b1 = [0.0f32; 4];
        for p in px {
            let proj = ((p[0] as f32 - e0[0]) * dir[0] + (p[1] as f32 - e0[1]) * dir[1] + (p[2] as f32 - e0[2]) * dir[2] + (p[3] as f32 - e0[3]) * dir[3]) * inv;
            let t = proj.clamp(0.0, 1.0);
            let idx = ((t * 15.0 + 0.5) as usize).min(15);
            let w1 = W4[idx] as f32 * (1.0 / 64.0);
            let w0 = 1.0 - w1;
            a00 += w0 * w0;
            a01 += w0 * w1;
            a11 += w1 * w1;
            for c in 0..4 {
                let v = p[c] as f32;
                b0[c] += w0 * v;
                b1[c] += w1 * v;
            }
        }
        let det = a00 * a11 - a01 * a01;
        if det.abs() > 1e-4 {
            let id = 1.0 / det;
            for c in 0..4 {
                e0[c] = ((a11 * b0[c] - a01 * b1[c]) * id).clamp(0.0, 255.0);
                e1[c] = ((a00 * b1[c] - a01 * b0[c]) * id).clamp(0.0, 255.0);
            }
        }
    }
    (e0, e1)
}

/// Error of coding `px` with the given indices under the endpoints `q0`/`q1` (no re-assignment).
fn error_fixed16(px: &[Px; 16], idx: &[u8; 16], q0: &[i32; 4], q1: &[i32; 4], bail: u32) -> u32 {
    let d = [q1[0] - q0[0], q1[1] - q0[1], q1[2] - q0[2], q1[3] - q0[3]];
    let mut total = 0u32;
    for (p, &k) in px.iter().zip(idx) {
        let w = W4[k as usize];
        let mut e = 0i32;
        for c in 0..4 {
            let v = (q0[c] * 64 + 32 + w * d[c]) >> 6;
            let df = p[c] - v;
            e += df * df;
        }
        total += e as u32;
        if total >= bail {
            return u32::MAX;
        }
    }
    total
}

fn encode_mode6(px: &[Px; 16], pr: &Preset) -> Cand {
    let cfg = cfg_of(6);
    let (f0, f1) = mode6_endpoints(px, pr.lsq_passes);
    // Endpoint rounding for both p-bit values; combos are tried best-rounding first.
    let q0 = [quant_endpoint(&f0, cfg, 0), quant_endpoint(&f0, cfg, 1)];
    let q1 = [quant_endpoint(&f1, cfg, 0), quant_endpoint(&f1, cfg, 1)];
    let mut order = [(0.0f32, 0usize, 0usize); 4];
    for p0 in 0..2 {
        for p1 in 0..2 {
            order[p0 * 2 + p1] = (q0[p0].2 + q1[p1].2, p0, p1);
        }
    }
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut best = SubsetFit { err: u32::MAX, ep: [[0; 4]; 2], p: [0; 2], idx: [0; 16] };
    for (n, &(_, p0, p1)) in order.iter().enumerate() {
        if n >= pr.p_combos && best.err > pr.exact_below {
            break;
        }
        // After the first full assignment, other p-bit combinations are screened with the
        // indices held fixed (a 4x cheaper evaluation) and only re-assigned when they look
        // no worse than the current best.
        if n > 0 {
            let fixed = error_fixed16(px, &best.idx, &q0[p0].1, &q1[p1].1, best.err.saturating_add(best.err / 4 + 4));
            if fixed == u32::MAX {
                continue;
            }
        }
        let (err, idx) = assign_indices(px, &q0[p0].1, &q1[p1].1, cfg, best.err);
        if err < best.err {
            best = SubsetFit { err, ep: [q0[p0].0, q1[p1].0], p: [p0 as u8, p1 as u8], idx };
        }
    }
    fix_anchor(&mut best, 0, 16, 4);
    let sf = best;
    Cand { err: sf.err, mode: 6, part: 0, rot: 0, ep: [sf.ep[0], sf.ep[1], [0; 4], [0; 4], [0; 4], [0; 4]], p: [sf.p[0], sf.p[1], 0, 0, 0, 0], idx: sf.idx, idx2: [0; 16] }
}

/// Mode 5: RGB with 2-bit indices, alpha with its own 2-bit indices, optional channel rotation.
fn encode_mode5(px: &[Px; 16], rot: u32, pr: &Preset) -> Cand {
    let mut t = *px;
    if rot > 0 {
        for p in &mut t {
            p.swap(rot as usize - 1, 3);
        }
    }
    let cfg = Cfg { cbits: 7, abits: 8, pmode: 0, nch: 3, ibits: 2 };
    let mut col = encode_subset(&t, cfg, pr.refine, false);
    // Alpha: 1-D fit, exact 8-bit endpoints.
    let (mut amin, mut amax) = (255i32, 0i32);
    for p in &t {
        amin = amin.min(p[3]);
        amax = amax.max(p[3]);
    }
    let mut best_a = (u32::MAX, [0u8; 2], [0u8; 16]);
    let spread = amax - amin;
    let mut cands = [(amin, amax), (amin, amax), (amin, amax)];
    if spread > 0 {
        // Pull the endpoints in a little: the 4-level palette interpolates between them.
        let shrink = spread / 8;
        cands[1] = (amin + shrink / 2, amax - shrink / 2);
        cands[2] = (amin + shrink, amax - shrink);
    }
    for &(a0, a1) in &cands {
        let mut idx = [0u8; 16];
        let mut e = 0u32;
        let pal = [interp(a0, a1, 0), interp(a0, a1, 21), interp(a0, a1, 43), interp(a0, a1, 64)];
        for (i, p) in t.iter().enumerate() {
            let mut be = i32::MAX;
            let mut bk = 0u8;
            for (k, pe) in pal.iter().enumerate() {
                let d = (p[3] - pe) * (p[3] - pe);
                if d < be {
                    be = d;
                    bk = k as u8;
                }
            }
            idx[i] = bk;
            e += be as u32;
        }
        if e < best_a.0 {
            best_a = (e, [a0 as u8, a1 as u8], idx);
        }
    }
    fix_anchor(&mut col, 0, 16, 2);
    let (mut aep, mut aidx) = (best_a.1, best_a.2);
    if aidx[0] >= 2 {
        aep.swap(0, 1);
        for k in &mut aidx {
            *k = 3 - *k;
        }
    }
    Cand {
        err: col.err.saturating_add(best_a.0),
        mode: 5,
        part: 0,
        rot: rot as u8,
        ep: [[col.ep[0][0], col.ep[0][1], col.ep[0][2], aep[0]], [col.ep[1][0], col.ep[1][1], col.ep[1][2], aep[1]], [0; 4], [0; 4], [0; 4], [0; 4]],
        p: [0; 6],
        idx: col.idx,
        idx2: aidx,
    }
}

/// A two-subset mode (1, 3 or 7) with an explicit partition.
fn encode_two_subset(px: &[Px; 16], mode: usize, part: usize, pr: &Preset, bail: u32) -> Cand {
    let cfg = cfg_of(mode);
    let mut g: [[Px; 16]; 2] = [[[0; 4]; 16]; 2];
    let mut pos = [[0usize; 16]; 2];
    let mut cnt = [0usize; 2];
    for i in 0..16 {
        let s = subset_of(mode, part, i);
        g[s][cnt[s]] = px[i];
        pos[s][cnt[s]] = i;
        cnt[s] += 1;
    }
    let mut cand = Cand::NONE;
    cand.mode = mode as u8;
    cand.part = part as u8;
    let mut total = 0u32;
    for s in 0..2 {
        let mut sf = encode_subset(&g[s][..cnt[s]], cfg, pr.refine, pr.part_full_p);
        if sf.err == u32::MAX {
            return Cand::NONE;
        }
        let anchor = anchor_of(mode, part, s);
        let apos = pos[s][..cnt[s]].iter().position(|&p| p == anchor).unwrap_or(0);
        fix_anchor(&mut sf, apos, cnt[s], cfg.ibits);
        total = total.saturating_add(sf.err);
        if total >= bail {
            return Cand::NONE;
        }
        cand.ep[s * 2] = sf.ep[0];
        cand.ep[s * 2 + 1] = sf.ep[1];
        if cfg.pmode == 2 {
            // Shared p-bit: both endpoints must carry the same parity. `encode_subset`
            // guarantees it for pmode 2, but a swap keeps it equal as well.
            cand.p[s * 2] = sf.p[0];
            cand.p[s * 2 + 1] = sf.p[0];
        } else {
            cand.p[s * 2] = sf.p[0];
            cand.p[s * 2 + 1] = sf.p[1];
        }
        for (k, &i) in pos[s][..cnt[s]].iter().enumerate() {
            cand.idx[i] = sf.idx[k];
        }
    }
    cand.err = total;
    cand
}

/// The 16-bit mask of a 2-subset partition (bit i set = texel i in subset 1).
const fn part2_masks() -> [u16; 64] {
    let mut m = [0u16; 64];
    let mut p = 0;
    while p < 64 {
        let mut i = 0;
        while i < 16 {
            if G_BC7_PARTITION2[p * 16 + i] != 0 {
                m[p] |= 1 << i;
            }
            i += 1;
        }
        p += 1;
    }
    m
}
static PART2_MASK: [u16; 64] = part2_masks();

/// Ideal subset mask of a block: split along the principal axis around the mean, refine with 2 k-means passes.
fn ideal_mask(px: &[Px; 16], nch: usize) -> u16 {
    let mut mean = [0.0f32; 4];
    for p in px {
        for c in 0..nch {
            mean[c] += p[c] as f32;
        }
    }
    for m in &mut mean {
        *m *= 1.0 / 16.0;
    }
    // Start: split by the brightest-contrast channel's side of the mean along the diagonal.
    let mut lo = [255i32; 4];
    let mut hi = [0i32; 4];
    for p in px {
        for c in 0..nch {
            lo[c] = lo[c].min(p[c]);
            hi[c] = hi[c].max(p[c]);
        }
    }
    let mut axis = [0.0f32; 4];
    for c in 0..nch {
        axis[c] = (hi[c] - lo[c]) as f32;
    }
    let mut mask = 0u16;
    for (i, p) in px.iter().enumerate() {
        let mut t = 0.0;
        for c in 0..nch {
            t += (p[c] as f32 - mean[c]) * axis[c];
        }
        if t > 0.0 {
            mask |= 1 << i;
        }
    }
    for _ in 0..2 {
        let mut sum = [[0.0f32; 4]; 2];
        let mut n = [0.0f32; 2];
        for (i, p) in px.iter().enumerate() {
            let s = usize::from(mask >> i & 1);
            n[s] += 1.0;
            for c in 0..nch {
                sum[s][c] += p[c] as f32;
            }
        }
        if n[0] == 0.0 || n[1] == 0.0 {
            break;
        }
        let mut cen = [[0.0f32; 4]; 2];
        for s in 0..2 {
            for c in 0..nch {
                cen[s][c] = sum[s][c] / n[s];
            }
        }
        let mut nm = 0u16;
        for (i, p) in px.iter().enumerate() {
            let (mut d0, mut d1) = (0.0f32, 0.0f32);
            for c in 0..nch {
                let a = p[c] as f32 - cen[0][c];
                let b = p[c] as f32 - cen[1][c];
                d0 += a * a;
                d1 += b * b;
            }
            if d1 < d0 {
                nm |= 1 << i;
            }
        }
        mask = nm;
    }
    mask
}

/// Predicted error of coding the texels selected by `mask` as one subset with an `n_levels`
/// palette: the scatter off the principal axis plus the along-axis rounding of the palette.
fn predict_subset_err(px: &[Px; 16], mask: u16, want: u16, nch: usize, n_levels: f32) -> f32 {
    let mut n = 0.0f32;
    let mut mean = [0.0f32; 4];
    for (i, p) in px.iter().enumerate() {
        if (mask >> i) & 1 == want {
            n += 1.0;
            for c in 0..nch {
                mean[c] += p[c] as f32;
            }
        }
    }
    if n < 2.0 {
        return 0.0;
    }
    for m in &mut mean {
        *m /= n;
    }
    let mut cov = [[0.0f32; 4]; 4];
    let mut trace = 0.0f32;
    for (i, p) in px.iter().enumerate() {
        if (mask >> i) & 1 == want {
            let mut d = [0.0f32; 4];
            for c in 0..nch {
                d[c] = p[c] as f32 - mean[c];
                trace += d[c] * d[c];
            }
            for a in 0..nch {
                for b in a..nch {
                    cov[a][b] += d[a] * d[b];
                }
            }
        }
    }
    for a in 0..nch {
        for b in 0..a {
            cov[a][b] = cov[b][a];
        }
    }
    let mut v = [1.0f32; 4];
    let mut lambda = 0.0f32;
    for _ in 0..3 {
        let mut nv = [0.0f32; 4];
        for a in 0..nch {
            for b in 0..nch {
                nv[a] += cov[a][b] * v[b];
            }
        }
        let len = nv.iter().map(|x| x * x).sum::<f32>().sqrt();
        if len < 1e-6 {
            return 0.0;
        }
        lambda = len / v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
        for c in 0..nch {
            v[c] = nv[c] / len;
        }
    }
    let perp = (trace - lambda).max(0.0);
    // Span along the axis, rounded by the palette.
    let (mut tmin, mut tmax) = (f32::INFINITY, f32::NEG_INFINITY);
    for (i, p) in px.iter().enumerate() {
        if (mask >> i) & 1 == want {
            let mut t = 0.0;
            for c in 0..nch {
                t += (p[c] as f32 - mean[c]) * v[c];
            }
            tmin = tmin.min(t);
            tmax = tmax.max(t);
        }
    }
    let step = (tmax - tmin) / (n_levels - 1.0);
    perp + n * step * step * (1.0 / 12.0)
}

/// Encode one 4x4 block.
pub fn encode_bc7_block(block: &[[u8; 4]; 16], quality: TexQuality) -> [u8; 16] {
    let pr = preset(quality);
    let mut px = [[0i32; 4]; 16];
    let mut opaque = true;
    let mut solid = true;
    for i in 0..16 {
        for c in 0..4 {
            px[i][c] = i32::from(block[i][c]);
        }
        opaque &= block[i][3] == 255;
        solid &= block[i] == block[0];
    }
    let mut best = encode_mode6(&px, &pr);
    if solid {
        // Mode 5 stores RGB with 7 bits and alpha exactly; keep whichever rounds closer.
        let c5 = encode_mode5(&px, 0, &pr);
        if c5.err < best.err {
            best = c5;
        }
        return best.pack();
    }
    if best.err <= pr.thresh {
        return best.pack();
    }
    // Mode 5 (also covers rotated alpha for blocks whose alpha varies independently).
    if !opaque || pr.mode5_opaque {
        let c5 = encode_mode5(&px, 0, &pr);
        if c5.err < best.err {
            best = c5;
        }
    }
    if !opaque && pr.rotations {
        for rot in 1..4 {
            let c = encode_mode5(&px, rot, &pr);
            if c.err < best.err {
                best = c;
            }
        }
    }
    if best.err == 0 {
        return best.pack();
    }
    // Pruned partition search for the 2-subset modes: rank the 64 partitions by distance to the
    // block's own 2-means split. A block that is not cleanly two-region (no partition within
    // `max_dist` texels of its split) is noise or texture: the extra modes would not pay off.
    let nch = if opaque { 3 } else { 4 };
    let ideal = ideal_mask(&px, nch);
    let mut ranked = [0u16; 64];
    let mut best_d = 16u16;
    for (p, r) in ranked.iter_mut().enumerate() {
        let x = (PART2_MASK[p] ^ ideal).count_ones() as u16;
        let d = x.min(16 - x);
        best_d = best_d.min(d);
        *r = (d << 8) | p as u16;
    }
    if best_d > pr.max_dist {
        return best.pack();
    }
    if pr.parts <= 2 {
        // Two smallest, no full sort.
        let (mut m0, mut m1) = (u16::MAX, u16::MAX);
        for &r in &ranked {
            if r < m0 {
                m1 = m0;
                m0 = r;
            } else if r < m1 {
                m1 = r;
            }
        }
        ranked[0] = m0;
        ranked[1] = m1;
    } else {
        ranked.sort_unstable();
    }
    if pr.gate.is_finite() {
        let top = PART2_MASK[(ranked[0] & 0xFF) as usize];
        let levels = if opaque { 8.0 } else { 4.0 };
        let predicted = predict_subset_err(&px, top, 0, nch, levels) + predict_subset_err(&px, top, 1, nch, levels);
        if predicted > best.err as f32 * pr.gate {
            return best.pack();
        }
    }
    let modes: &[usize] = if !opaque {
        &[7]
    } else if pr.mode7_opaque {
        &[1, 3, 7]
    } else {
        &[1, 3]
    };
    for &r in ranked.iter().take(pr.parts) {
        let part = (r & 0xFF) as usize;
        for &mode in modes {
            let c = encode_two_subset(&px, mode, part, &pr, best.err);
            if c.err < best.err {
                best = c;
            }
        }
    }
    best.pack()
}

/// Gather the 4x4 block at block coordinates (bx, by), clamping at the image edge.
#[inline]
pub(super) fn gather_block(w: usize, h: usize, rgba: &[u8], bx: usize, by: usize) -> [[u8; 4]; 16] {
    let mut b = [[0u8; 4]; 16];
    if bx * 4 + 4 <= w && by * 4 + 4 <= h {
        for py in 0..4 {
            let row = ((by * 4 + py) * w + bx * 4) * 4;
            let src = &rgba[row..row + 16];
            for px in 0..4 {
                b[py * 4 + px].copy_from_slice(&src[px * 4..px * 4 + 4]);
            }
        }
    } else {
        for py in 0..4 {
            let y = (by * 4 + py).min(h - 1);
            for px in 0..4 {
                let x = (bx * 4 + px).min(w - 1);
                let i = (y * w + x) * 4;
                b[py * 4 + px].copy_from_slice(&rgba[i..i + 4]);
            }
        }
    }
    b
}

/// Encode an RGBA8 image (`w * h * 4` bytes) to BC7.
pub fn encode_bc7(w: u32, h: u32, rgba: &[u8], quality: TexQuality) -> Vec<u8> {
    let (w, h) = (w.max(1) as usize, h.max(1) as usize);
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    let mut out = vec![0u8; bw * bh * 16];
    for by in 0..bh {
        for bx in 0..bw {
            let blk = gather_block(w, h, rgba, bx, by);
            let e = encode_bc7_block(&blk, quality);
            out[(by * bw + bx) * 16..][..16].copy_from_slice(&e);
        }
    }
    out
}
