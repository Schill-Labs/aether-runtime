//! ETC2 RGB8, ETC2 RGBA8 (EAC alpha) and EAC R11/RG11: a complete block decoder and an encoder.
//!
//! The decoder handles every ETC2 colour mode (individual, differential, T, H, planar). The encoder
//! writes individual, differential (both flips, per-half table choice) and planar blocks and keeps the
//! lowest-error one; it does not emit T/H. Pixel `(x, y)` of a block is bit `x * 4 + y` of the selector
//! words, so selector storage is column-major.

/// ETC1/ETC2 intensity modifiers by `[table][selector bits msb<<1|lsb]`: `+a, +b, -a, -b`.
const MODIFIERS: [[i32; 4]; 8] = [
    [2, 8, -2, -8],
    [5, 17, -5, -17],
    [9, 29, -9, -29],
    [13, 42, -13, -42],
    [18, 60, -18, -60],
    [24, 80, -24, -80],
    [33, 106, -33, -106],
    [47, 183, -47, -183],
];

/// T and H mode distances.
const DISTANCES: [i32; 8] = [3, 6, 11, 16, 23, 32, 41, 64];

/// EAC modifier table `[table][selector]`.
const EAC_TABLE: [[i32; 8]; 16] = [
    [-3, -6, -9, -15, 2, 5, 8, 14],
    [-3, -7, -10, -13, 2, 6, 9, 12],
    [-2, -5, -8, -13, 1, 4, 7, 12],
    [-2, -4, -6, -13, 1, 3, 5, 12],
    [-3, -6, -8, -12, 2, 5, 7, 11],
    [-3, -7, -9, -11, 2, 6, 8, 10],
    [-4, -7, -8, -11, 3, 6, 7, 10],
    [-3, -5, -8, -11, 2, 4, 7, 10],
    [-2, -6, -8, -10, 1, 5, 7, 9],
    [-2, -5, -8, -10, 1, 4, 7, 9],
    [-2, -4, -8, -10, 1, 3, 7, 9],
    [-2, -5, -7, -10, 1, 4, 6, 9],
    [-3, -4, -7, -10, 2, 3, 6, 9],
    [-1, -2, -3, -10, 0, 1, 2, 9],
    [-4, -6, -8, -9, 3, 5, 7, 8],
    [-3, -5, -7, -9, 2, 4, 6, 8],
];

fn clamp8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

fn expand4(v: u32) -> i32 {
    (v * 17) as i32
}

fn expand5(v: u32) -> i32 {
    ((v << 3) | (v >> 2)) as i32
}

fn sext3(v: u32) -> i32 {
    ((v & 7) as i32) - if v & 4 != 0 { 8 } else { 0 }
}

#[derive(PartialEq, Eq, Debug)]
enum ColourMode {
    Individual,
    Differential,
    T,
    H,
    Planar,
}

fn colour_mode(b: &[u8; 8]) -> ColourMode {
    if b[3] & 2 == 0 {
        return ColourMode::Individual;
    }
    let sum = |byte: u8| i32::from(byte >> 3) + sext3(u32::from(byte & 7));
    if !(0..=31).contains(&sum(b[0])) {
        ColourMode::T
    } else if !(0..=31).contains(&sum(b[1])) {
        ColourMode::H
    } else if !(0..=31).contains(&sum(b[2])) {
        ColourMode::Planar
    } else {
        ColourMode::Differential
    }
}

fn selector(b: &[u8; 8], k: usize) -> usize {
    let msb = u16::from_be_bytes([b[4], b[5]]);
    let lsb = u16::from_be_bytes([b[6], b[7]]);
    ((((msb >> k) & 1) << 1) | ((lsb >> k) & 1)) as usize
}

/// Decode an ETC2 RGB block to 16 `[r, g, b]` texels, row major.
pub fn decode_etc2_rgb_block(b: &[u8; 8]) -> [[u8; 3]; 16] {
    let mut out = [[0u8; 3]; 16];
    match colour_mode(b) {
        ColourMode::Individual | ColourMode::Differential => {
            let (c1, c2) = if b[3] & 2 == 0 {
                (
                    [expand4(u32::from(b[0] >> 4)), expand4(u32::from(b[1] >> 4)), expand4(u32::from(b[2] >> 4))],
                    [expand4(u32::from(b[0] & 15)), expand4(u32::from(b[1] & 15)), expand4(u32::from(b[2] & 15))],
                )
            } else {
                let base = |i: usize| u32::from(b[i] >> 3);
                let c2 = |i: usize| (base(i) as i32 + sext3(u32::from(b[i] & 7))) as u32;
                (
                    [expand5(base(0)), expand5(base(1)), expand5(base(2))],
                    [expand5(c2(0)), expand5(c2(1)), expand5(c2(2))],
                )
            };
            let tables = [usize::from((b[3] >> 5) & 7), usize::from((b[3] >> 2) & 7)];
            let flip = b[3] & 1 != 0;
            for k in 0..16 {
                let (x, y) = (k / 4, k % 4);
                let sub = usize::from(if flip { y >= 2 } else { x >= 2 });
                let m = MODIFIERS[tables[sub]][selector(b, k)];
                let c = if sub == 0 { c1 } else { c2 };
                out[y * 4 + x] = [clamp8(c[0] + m), clamp8(c[1] + m), clamp8(c[2] + m)];
            }
        }
        mode @ (ColourMode::T | ColourMode::H) => {
            let (c0, c1, dist_index);
            if mode == ColourMode::T {
                let r0 = u32::from(((b[0] & 0x18) >> 1) | (b[0] & 3));
                c0 = [expand4(r0), expand4(u32::from(b[1] >> 4)), expand4(u32::from(b[1] & 15))];
                c1 = [expand4(u32::from(b[2] >> 4)), expand4(u32::from(b[2] & 15)), expand4(u32::from(b[3] >> 4))];
                dist_index = usize::from(((b[3] & 0x0c) >> 1) | (b[3] & 1));
            } else {
                let r0 = u32::from((b[0] & 0x78) >> 3);
                let g0 = u32::from(((b[0] & 7) << 1) | ((b[1] & 0x10) >> 4));
                let b0 = u32::from((b[1] & 8) | ((b[1] & 3) << 1) | ((b[2] & 0x80) >> 7));
                let r1 = u32::from((b[2] & 0x78) >> 3);
                let g1 = u32::from(((b[2] & 7) << 1) | ((b[3] & 0x80) >> 7));
                let b1 = u32::from((b[3] & 0x78) >> 3);
                c0 = [expand4(r0), expand4(g0), expand4(b0)];
                c1 = [expand4(r1), expand4(g1), expand4(b1)];
                let ordered = u32::from(r0 << 8 | g0 << 4 | b0 >= r1 << 8 | g1 << 4 | b1) as usize;
                dist_index = usize::from(b[3] & 4) | (usize::from(b[3] & 1) << 1) | ordered;
            }
            let d = DISTANCES[dist_index];
            let shift = |c: [i32; 3], s: i32| [clamp8(c[0] + s), clamp8(c[1] + s), clamp8(c[2] + s)];
            let plain = |c: [i32; 3]| shift(c, 0);
            let paint = if mode == ColourMode::T {
                [plain(c0), shift(c1, d), plain(c1), shift(c1, -d)]
            } else {
                [shift(c0, d), shift(c0, -d), shift(c1, d), shift(c1, -d)]
            };
            for k in 0..16 {
                let (x, y) = (k / 4, k % 4);
                out[y * 4 + x] = paint[selector(b, k)];
            }
        }
        ColourMode::Planar => {
            let g = |v: u8, shift: u32, mask: u32| (u32::from(v) >> shift) & mask;
            let ro = g(b[0], 1, 0x3f);
            let go = (g(b[0], 0, 1) << 6) | g(b[1], 1, 0x3f);
            let bo = (g(b[1], 0, 1) << 5) | (u32::from(b[2] & 0x18)) | (u32::from(b[2] & 3) << 1) | g(b[3], 7, 1);
            let rh = (g(b[3], 2, 0x1f) << 1) | g(b[3], 0, 1);
            let gh = g(b[4], 1, 0x7f);
            let bh = (g(b[4], 0, 1) << 5) | g(b[5], 3, 0x1f);
            let rv = (g(b[5], 0, 7) << 3) | g(b[6], 5, 7);
            let gv = (g(b[6], 0, 0x1f) << 2) | g(b[7], 6, 3);
            let bv = g(b[7], 0, 0x3f);
            let e6 = |v: u32| ((v << 2) | (v >> 4)) as i32;
            let e7 = |v: u32| ((v << 1) | (v >> 6)) as i32;
            let (o, h, v) = ([e6(ro), e7(go), e6(bo)], [e6(rh), e7(gh), e6(bh)], [e6(rv), e7(gv), e6(bv)]);
            for y in 0..4 {
                for x in 0..4 {
                    let c = |i: usize| clamp8((x * (h[i] - o[i]) + y * (v[i] - o[i]) + 4 * o[i] + 2) >> 2);
                    out[(y * 4 + x) as usize] = [c(0), c(1), c(2)];
                }
            }
        }
    }
    out
}

/// Decode an EAC block. `r11` selects the 11-bit R11/RG11 reconstruction (rounded to 8 bits); otherwise
/// the 8-bit alpha reconstruction of ETC2 RGBA8 is used. Output is row major.
pub fn decode_eac_block(b: &[u8], r11: bool) -> [u8; 16] {
    let base = i32::from(b[0]);
    let mult = i32::from(b[1] >> 4);
    let table = &EAC_TABLE[usize::from(b[1] & 15)];
    let sels = b[2..8].iter().fold(0u64, |a, &v| (a << 8) | u64::from(v));
    let mut out = [0u8; 16];
    for k in 0..16 {
        let s = ((sels >> (45 - 3 * k)) & 7) as usize;
        let (x, y) = (k / 4, k % 4);
        out[y * 4 + x] = if r11 {
            let m = if mult == 0 { table[s] } else { table[s] * mult * 8 };
            let v = (base * 8 + 4 + m).clamp(0, 2047);
            ((v * 255 + 1023) / 2047) as u8
        } else {
            clamp8(base + table[s] * mult.max(1))
        };
    }
    out
}

// -------------------------------------------------------------------------------------------------
// Encoder
// -------------------------------------------------------------------------------------------------

type Px = [[u8; 3]; 16];

fn sq(a: i32) -> u32 {
    (a * a) as u32
}

fn block_error(a: &Px, b: &Px) -> u32 {
    a.iter().zip(b).map(|(p, q)| (0..3).map(|c| sq(i32::from(p[c]) - i32::from(q[c]))).sum::<u32>()).sum()
}

/// Cheapest table and selectors for one half block (`idx` pixels, column-major order index `k`).
fn best_half(px: &Px, ks: &[usize; 8], base: [i32; 3]) -> (u32, usize, [u8; 8]) {
    let mut best = (u32::MAX, 0usize, [0u8; 8]);
    for (t, mods) in MODIFIERS.iter().enumerate() {
        let mut err = 0u32;
        let mut sel = [0u8; 8];
        for (i, &k) in ks.iter().enumerate() {
            let p = px[(k % 4) * 4 + k / 4];
            let mut e_best = u32::MAX;
            for (s, &m) in mods.iter().enumerate() {
                let e: u32 = (0..3).map(|c| sq(i32::from(p[c]) - i32::from(clamp8(base[c] + m)))).sum();
                if e < e_best {
                    e_best = e;
                    sel[i] = s as u8;
                }
            }
            err += e_best;
            if err >= best.0 {
                break;
            }
        }
        if err < best.0 {
            best = (err, t, sel);
        }
    }
    best
}

fn half_indices(flip: bool, sub: usize) -> [usize; 8] {
    let mut out = [0usize; 8];
    let mut n = 0;
    for k in 0..16 {
        let (x, y) = (k / 4, k % 4);
        if usize::from(if flip { y >= 2 } else { x >= 2 }) == sub {
            out[n] = k;
            n += 1;
        }
    }
    out
}

fn put_selectors(block: &mut [u8; 8], k: usize, s: u8) {
    let (mut msb, mut lsb) = (u16::from_be_bytes([block[4], block[5]]), u16::from_be_bytes([block[6], block[7]]));
    msb |= u16::from(s >> 1) << k;
    lsb |= u16::from(s & 1) << k;
    block[4..6].copy_from_slice(&msb.to_be_bytes());
    block[6..8].copy_from_slice(&lsb.to_be_bytes());
}

fn mean_of(px: &Px, ks: &[usize; 8]) -> [f32; 3] {
    let mut s = [0f32; 3];
    for &k in ks {
        let p = px[(k % 4) * 4 + k / 4];
        for c in 0..3 {
            s[c] += f32::from(p[c]);
        }
    }
    s.map(|v| v / 8.0)
}

fn encode_etc1_modes(px: &Px) -> (u32, [u8; 8]) {
    let mut best = (u32::MAX, [0u8; 8]);
    for flip in [false, true] {
        let ks = [half_indices(flip, 0), half_indices(flip, 1)];
        let means = [mean_of(px, &ks[0]), mean_of(px, &ks[1])];
        // individual: 4-bit colours
        let q4: Vec<[u32; 3]> = means.iter().map(|m| m.map(|v| (v / 17.0).round().clamp(0.0, 15.0) as u32)).collect();
        // differential: 5-bit colours, second is within [-4, 3] of the first
        let q5a: [u32; 3] = means[0].map(|v| (v * 31.0 / 255.0).round().clamp(0.0, 31.0) as u32);
        let q5b_raw: [u32; 3] = means[1].map(|v| (v * 31.0 / 255.0).round().clamp(0.0, 31.0) as u32);
        let mut q5b = [0u32; 3];
        for c in 0..3 {
            q5b[c] = (q5b_raw[c] as i32).clamp(q5a[c] as i32 - 4, q5a[c] as i32 + 3).clamp(0, 31) as u32;
        }
        for diff in [false, true] {
            let (c0, c1) = if diff {
                (q5a.map(|v| expand5(v)), q5b.map(|v| expand5(v)))
            } else {
                (q4[0].map(|v| expand4(v)), q4[1].map(|v| expand4(v)))
            };
            let (e0, t0, s0) = best_half(px, &ks[0], c0);
            let (e1, t1, s1) = best_half(px, &ks[1], c1);
            let total = e0.saturating_add(e1);
            if total >= best.0 {
                continue;
            }
            let mut blk = [0u8; 8];
            if diff {
                for c in 0..3 {
                    let d = (q5b[c] as i32 - q5a[c] as i32) & 7;
                    blk[c] = ((q5a[c] as u8) << 3) | d as u8;
                }
            } else {
                for c in 0..3 {
                    blk[c] = ((q4[0][c] as u8) << 4) | q4[1][c] as u8;
                }
            }
            blk[3] = ((t0 as u8) << 5) | ((t1 as u8) << 2) | (u8::from(diff) << 1) | u8::from(flip);
            for (i, &k) in ks[0].iter().enumerate() {
                put_selectors(&mut blk, k, s0[i]);
            }
            for (i, &k) in ks[1].iter().enumerate() {
                put_selectors(&mut blk, k, s1[i]);
            }
            best = (total, blk);
        }
    }
    best
}

/// Pack a planar block, choosing the unused bits so the decoder picks planar mode.
fn pack_planar(o: [u32; 3], h: [u32; 3], v: [u32; 3]) -> Option<[u8; 8]> {
    // o: R6 G7 B6, h: R6 G7 B6, v: R6 G7 B6
    let mut b = [0u8; 8];
    b[0] = ((o[0] << 1) | (o[1] >> 6)) as u8;
    b[1] = (((o[1] & 0x3f) << 1) | (o[2] >> 5)) as u8;
    b[2] = (o[2] & 0x18) as u8 | ((o[2] >> 1) & 3) as u8;
    b[3] = (((o[2] & 1) << 7) | ((h[0] >> 1) << 2) | (h[0] & 1)) as u8 | 0x02;
    b[4] = ((h[1] << 1) | (h[2] >> 5)) as u8;
    b[5] = (((h[2] & 0x1f) << 3) | (v[0] >> 3)) as u8;
    b[6] = (((v[0] & 7) << 5) | (v[1] >> 2)) as u8;
    b[7] = (((v[1] & 3) << 6) | v[2]) as u8;
    // free bits: 63 (b0 b7), 55 (b1 b7), 47 (b2 b7), 46, 45 (b2 b6, b5), 42 (b2 b2)
    for m in 0..64u32 {
        let mut t = b;
        t[0] |= ((m & 1) as u8) << 7;
        t[1] |= (((m >> 1) & 1) as u8) << 7;
        t[2] |= (((m >> 2) & 1) as u8) << 7 | (((m >> 3) & 1) as u8) << 6 | (((m >> 4) & 1) as u8) << 5 | (((m >> 5) & 1) as u8) << 2;
        if colour_mode(&t) == ColourMode::Planar {
            return Some(t);
        }
    }
    None
}

fn encode_planar(px: &Px) -> Option<(u32, [u8; 8])> {
    let mut o = [0u32; 3];
    let mut h = [0u32; 3];
    let mut v = [0u32; 3];
    let maxv = [63.0f32, 127.0, 63.0];
    for c in 0..3 {
        let (mut sum, mut sx, mut sy) = (0f32, 0f32, 0f32);
        for y in 0..4 {
            for x in 0..4 {
                let val = f32::from(px[y * 4 + x][c]);
                sum += val;
                sx += (x as f32 - 1.5) * val;
                sy += (y as f32 - 1.5) * val;
            }
        }
        let (bx, by) = (sx / 20.0, sy / 20.0);
        let a = sum / 16.0 - 1.5 * bx - 1.5 * by;
        let q = |val: f32| ((val.clamp(0.0, 255.0)) * maxv[c] / 255.0).round() as u32;
        o[c] = q(a);
        h[c] = q(a + 4.0 * bx);
        v[c] = q(a + 4.0 * by);
    }
    let blk = pack_planar(o, h, v)?;
    let dec = decode_etc2_rgb_block(&blk);
    Some((block_error(px, &dec), blk))
}

/// Encode 16 RGB texels (row major) as one ETC2 RGB block: the lowest-error of individual,
/// differential and planar.
pub fn encode_etc2_rgb_block(px: &Px) -> [u8; 8] {
    let (mut err, mut blk) = encode_etc1_modes(px);
    if err > 0 {
        if let Some((pe, pb)) = encode_planar(px) {
            if pe < err {
                err = pe;
                blk = pb;
            }
        }
    }
    let _ = err;
    blk
}

/// Encode one channel of 16 values (row major) as an EAC block. `r11` matches the 11-bit
/// reconstruction (`+0.5` offset), otherwise the 8-bit alpha reconstruction.
pub fn encode_eac_block(vals: &[u8; 16], r11: bool) -> [u8; 8] {
    let (mn, mx) = vals.iter().fold((255i32, 0i32), |(a, b), &v| (a.min(i32::from(v)), b.max(i32::from(v))));
    // work in half units so the 11-bit +0.5 bias is an integer
    let bias2 = i32::from(r11);
    let mut best = (u64::MAX, [0u8; 8]);
    for (ti, table) in EAC_TABLE.iter().enumerate() {
        let span = table[7] - table[3];
        let est = (((mx - mn) as f32) / span as f32).round() as i32;
        for mult in (est - 1).max(1)..=(est + 1).clamp(1, 15) {
            // centre the table's range on the data
            let centre = (mn + mx) as f32 / 2.0;
            let tab_mid = (table[7] + table[3]) as f32 / 2.0 * mult as f32;
            let base0 = (centre - tab_mid - 0.5 * bias2 as f32).round() as i32;
            for base in (base0 - 1)..=(base0 + 1) {
                if !(0..=255).contains(&base) {
                    continue;
                }
                let mut err = 0u64;
                let mut sels = 0u64;
                for (i, &v) in vals.iter().enumerate() {
                    let (x, y) = (i % 4, i / 4);
                    let k = x * 4 + y;
                    let mut e_best = i64::MAX;
                    let mut s_best = 0u64;
                    for (s, &m) in table.iter().enumerate() {
                        let recon2 = 2 * (base + m * mult).clamp(0, 255) + bias2;
                        let e = i64::from((2 * i32::from(v) - recon2).pow(2));
                        if e < e_best {
                            e_best = e;
                            s_best = s as u64;
                        }
                    }
                    err += e_best as u64;
                    sels |= s_best << (45 - 3 * k);
                }
                if err < best.0 {
                    let mut blk = [0u8; 8];
                    blk[0] = base as u8;
                    blk[1] = ((mult as u8) << 4) | ti as u8;
                    for j in 0..6 {
                        blk[2 + j] = (sels >> (40 - 8 * j)) as u8;
                    }
                    best = (err, blk);
                }
            }
        }
    }
    if mn == mx {
        // exact constants: table 13 selector 4 is 0, so base alone gives the value (alpha form)
        let mut blk = [0u8; 8];
        let base = if r11 { mn } else { mn };
        blk[0] = base as u8;
        blk[1] = (1 << 4) | 13;
        let sel = 4u64;
        let sels: u64 = (0..16).fold(0, |a, k| a | (sel << (45 - 3 * k)));
        for j in 0..6 {
            blk[2 + j] = (sels >> (40 - 8 * j)) as u8;
        }
        let dec = decode_eac_block(&blk, r11);
        let err: u64 = dec.iter().zip(vals).map(|(&a, &b)| u64::from((i32::from(a) - i32::from(b)).unsigned_abs().pow(2))).sum();
        let cur: u64 = decode_eac_block(&best.1, r11).iter().zip(vals).map(|(&a, &b)| u64::from((i32::from(a) - i32::from(b)).unsigned_abs().pow(2))).sum();
        if err <= cur {
            best.1 = blk;
        }
    }
    best.1
}

// -------------------------------------------------------------------------------------------------
// Levels
// -------------------------------------------------------------------------------------------------

/// Which ETC2/EAC layout a level uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EtcKind {
    Rgb,
    Rgba,
    EacR,
    EacRg,
}

impl EtcKind {
    pub fn block_bytes(self) -> usize {
        match self {
            EtcKind::Rgb | EtcKind::EacR => 8,
            EtcKind::Rgba | EtcKind::EacRg => 16,
        }
    }
}

fn gather(rgba: &[u8], w: usize, h: usize, bx: usize, by: usize) -> [[u8; 4]; 16] {
    let mut out = [[0u8; 4]; 16];
    for y in 0..4 {
        for x in 0..4 {
            let (sx, sy) = ((bx * 4 + x).min(w - 1), (by * 4 + y).min(h - 1));
            let i = (sy * w + sx) * 4;
            out[y * 4 + x] = [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]];
        }
    }
    out
}

/// Encode a `w x h` RGBA8 level.
pub fn encode_etc2(w: u32, h: u32, rgba: &[u8], kind: EtcKind) -> Vec<u8> {
    let (w, h) = (w.max(1) as usize, h.max(1) as usize);
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    let mut out = Vec::with_capacity(bw * bh * kind.block_bytes());
    for by in 0..bh {
        for bx in 0..bw {
            let blk = gather(rgba, w, h, bx, by);
            let chan = |c: usize| -> [u8; 16] { std::array::from_fn(|i| blk[i][c]) };
            let rgb = || -> Px { std::array::from_fn(|i| [blk[i][0], blk[i][1], blk[i][2]]) };
            match kind {
                EtcKind::Rgb => out.extend_from_slice(&encode_etc2_rgb_block(&rgb())),
                EtcKind::Rgba => {
                    out.extend_from_slice(&encode_eac_block(&chan(3), false));
                    out.extend_from_slice(&encode_etc2_rgb_block(&rgb()));
                }
                EtcKind::EacR => out.extend_from_slice(&encode_eac_block(&chan(0), true)),
                EtcKind::EacRg => {
                    out.extend_from_slice(&encode_eac_block(&chan(0), true));
                    out.extend_from_slice(&encode_eac_block(&chan(1), true));
                }
            }
        }
    }
    out
}

/// Decode a `w x h` level to RGBA8 (EAC R/RG put the value in R (and G) with B 0 and A 255).
pub fn decode_etc2(w: u32, h: u32, data: &[u8], kind: EtcKind) -> Vec<u8> {
    let (w, h) = (w.max(1) as usize, h.max(1) as usize);
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    let mut out = vec![0u8; w * h * 4];
    for by in 0..bh {
        for bx in 0..bw {
            let blk = &data[(by * bw + bx) * kind.block_bytes()..][..kind.block_bytes()];
            let mut px = [[0u8, 0, 0, 255]; 16];
            match kind {
                EtcKind::Rgb | EtcKind::Rgba => {
                    let (alpha, colour) = if kind == EtcKind::Rgba { (Some(decode_eac_block(&blk[..8], false)), &blk[8..]) } else { (None, blk) };
                    let rgb = decode_etc2_rgb_block(colour.try_into().unwrap());
                    for i in 0..16 {
                        px[i] = [rgb[i][0], rgb[i][1], rgb[i][2], alpha.map_or(255, |a| a[i])];
                    }
                }
                EtcKind::EacR => {
                    let r = decode_eac_block(blk, true);
                    for i in 0..16 {
                        px[i] = [r[i], 0, 0, 255];
                    }
                }
                EtcKind::EacRg => {
                    let (r, g) = (decode_eac_block(&blk[..8], true), decode_eac_block(&blk[8..], true));
                    for i in 0..16 {
                        px[i] = [r[i], g[i], 0, 255];
                    }
                }
            }
            for y in 0..4 {
                for x in 0..4 {
                    let (dx, dy) = (bx * 4 + x, by * 4 + y);
                    if dx < w && dy < h {
                        out[(dy * w + dx) * 4..][..4].copy_from_slice(&px[y * 4 + x]);
                    }
                }
            }
        }
    }
    out
}
