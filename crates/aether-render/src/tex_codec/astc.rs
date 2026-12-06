//! ASTC LDR: an encoder for the single-partition, single-plane blocks (CEM 0/4/8/12) and a decoder
//! for the same set plus void-extent blocks. Block footprints 4x4, 6x6 and 8x8 are tuned; any
//! footprint from 4x4 to 12x12 works.
//!
//! The encoder follows the format rules a hardware decoder applies: the endpoint ISE range is the
//! highest range whose bit count fits next to the weights, endpoint values use bit/trit/quint ISE
//! coding, weights use bit-only ranges (2..32 levels) on a grid that may be smaller than the block
//! (bilinear infill). The decoder is verified against an independent ASTC decoder in the
//! aether-host cook tests.

use super::bc7::fit_endpoints_pub;
use super::TexQuality;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------------------------
// ISE (integer sequence encoding)
// ---------------------------------------------------------------------------------------------

/// `(mantissa bits, trits, quints)` per range index 0..=20 (2, 3, 4, 5, 6, 8, ... 256 levels).
const RANGES: [(u32, u32, u32); 21] = [
    (1, 0, 0),
    (0, 1, 0),
    (2, 0, 0),
    (0, 0, 1),
    (1, 1, 0),
    (3, 0, 0),
    (1, 0, 1),
    (2, 1, 0),
    (4, 0, 0),
    (2, 0, 1),
    (3, 1, 0),
    (5, 0, 0),
    (3, 0, 1),
    (4, 1, 0),
    (6, 0, 0),
    (4, 0, 1),
    (5, 1, 0),
    (7, 0, 0),
    (5, 0, 1),
    (6, 1, 0),
    (8, 0, 0),
];

fn range_levels(r: usize) -> u32 {
    let (b, t, q) = RANGES[r];
    (1 + 2 * t + 4 * q) << b
}

/// Bits used by `n` values of range `r`.
pub fn ise_bits(n: u32, r: usize) -> u32 {
    let (b, t, q) = RANGES[r];
    b * n + (t * 8 * n).div_ceil(5) + (q * 7 * n).div_ceil(3)
}

/// Trit values of the 8-bit packed trit block `t` (spec C.2.12 decode).
fn decode_trits(t: u32) -> [u32; 5] {
    let bit = |i: u32| (t >> i) & 1;
    let bits = |hi: u32, lo: u32| (t >> lo) & ((1 << (hi - lo + 1)) - 1);
    let (c, t4, t3);
    if bits(4, 2) == 7 {
        c = (bits(7, 5) << 2) | bits(1, 0);
        t4 = 2;
        t3 = 2;
    } else {
        c = bits(4, 0);
        if bits(6, 5) == 3 {
            t4 = 2;
            t3 = bit(7);
        } else {
            t4 = bit(7);
            t3 = bits(6, 5);
        }
    }
    let cb = |i: u32| (c >> i) & 1;
    let (t2, t1, t0);
    if c & 3 == 3 {
        t2 = 2;
        t1 = cb(4);
        t0 = (cb(3) << 1) | (cb(2) & !cb(3) & 1);
    } else if (c >> 2) & 3 == 3 {
        t2 = 2;
        t1 = 2;
        t0 = c & 3;
    } else {
        t2 = cb(4);
        t1 = (c >> 2) & 3;
        t0 = (cb(1) << 1) | (cb(0) & !cb(1) & 1);
    }
    [t0, t1, t2, t3, t4]
}

/// Quint values of the 7-bit packed quint block `q`.
fn decode_quints(q: u32) -> [u32; 3] {
    let bit = |i: u32| (q >> i) & 1;
    let bits = |hi: u32, lo: u32| (q >> lo) & ((1 << (hi - lo + 1)) - 1);
    let (q2, q1, q0);
    if bits(2, 1) == 3 && bits(6, 5) == 0 {
        q2 = (bit(0) << 2) | ((bit(4) & !bit(0) & 1) << 1) | (bit(3) & !bit(0) & 1);
        q1 = 4;
        q0 = 4;
    } else {
        let c;
        if bits(2, 1) == 3 {
            q2 = 4;
            c = (bits(4, 3) << 3) | ((!bits(6, 5) & 3) << 1) | bit(0);
        } else {
            q2 = bits(6, 5);
            c = bits(4, 0);
        }
        if c & 7 == 5 {
            q1 = 4;
            q0 = (c >> 3) & 3;
        } else {
            q1 = (c >> 3) & 3;
            q0 = c & 7;
        }
    }
    [q0, q1, q2]
}

struct IseTables {
    trit: Vec<u8>,  // 243 entries: packed trits -> T
    quint: Vec<u8>, // 125 entries: packed quints -> Q
}

fn ise_tables() -> &'static IseTables {
    static T: OnceLock<IseTables> = OnceLock::new();
    T.get_or_init(|| {
        let mut trit = vec![0u8; 243];
        for t in 0..256u32 {
            let v = decode_trits(t);
            if v.iter().all(|&x| x < 3) {
                let key = v[0] + 3 * v[1] + 9 * v[2] + 27 * v[3] + 81 * v[4];
                trit[key as usize] = t as u8;
            }
        }
        let mut quint = vec![0u8; 125];
        for q in 0..128u32 {
            let v = decode_quints(q);
            if v.iter().all(|&x| x < 5) {
                let key = v[0] + 5 * v[1] + 25 * v[2];
                quint[key as usize] = q as u8;
            }
        }
        IseTables { trit, quint }
    })
}

struct BitSink {
    v: u128,
    pos: u32,
}

impl BitSink {
    fn put(&mut self, val: u32, n: u32) {
        if n > 0 {
            self.v |= (u128::from(val) & ((1u128 << n) - 1)) << self.pos;
            self.pos += n;
        }
    }
}

/// ISE-encode `vals` (each `< levels(r)`) into `sink`.
fn ise_encode(vals: &[u32], r: usize, sink: &mut BitSink) {
    let (b, t, q) = RANGES[r];
    if t == 0 && q == 0 {
        for &v in vals {
            sink.put(v, b);
        }
        return;
    }
    let tabs = ise_tables();
    let mask = (1u32 << b) - 1;
    if t == 1 {
        for chunk in vals.chunks(5) {
            let mut m = [0u32; 5];
            let mut tr = [0u32; 5];
            for (i, &v) in chunk.iter().enumerate() {
                m[i] = v & mask;
                tr[i] = v >> b;
            }
            let key = tr[0] + 3 * tr[1] + 9 * tr[2] + 27 * tr[3] + 81 * tr[4];
            let tt = u32::from(tabs.trit[key as usize]);
            const TB: [u32; 5] = [2, 2, 1, 2, 1];
            let mut off = 0;
            for i in 0..chunk.len() {
                sink.put(m[i], b);
                sink.put((tt >> off) & ((1 << TB[i]) - 1), TB[i]);
                off += TB[i];
            }
        }
    } else {
        for chunk in vals.chunks(3) {
            let mut m = [0u32; 3];
            let mut qu = [0u32; 3];
            for (i, &v) in chunk.iter().enumerate() {
                m[i] = v & mask;
                qu[i] = v >> b;
            }
            let key = qu[0] + 5 * qu[1] + 25 * qu[2];
            let qq = u32::from(tabs.quint[key as usize]);
            const QB: [u32; 3] = [3, 2, 2];
            let mut off = 0;
            for i in 0..chunk.len() {
                sink.put(m[i], b);
                sink.put((qq >> off) & ((1 << QB[i]) - 1), QB[i]);
                off += QB[i];
            }
        }
    }
}

struct BitSrc {
    v: u128,
    pos: u32,
}

impl BitSrc {
    fn take(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let r = ((self.v >> self.pos) & ((1u128 << n) - 1)) as u32;
        self.pos += n;
        r
    }
}

fn ise_decode(count: usize, r: usize, src: &mut BitSrc) -> Vec<u32> {
    let (b, t, q) = RANGES[r];
    let mut out = Vec::with_capacity(count);
    if t == 0 && q == 0 {
        for _ in 0..count {
            out.push(src.take(b));
        }
        return out;
    }
    if t == 1 {
        const TB: [u32; 5] = [2, 2, 1, 2, 1];
        let mut left = count;
        while left > 0 {
            let n = left.min(5);
            let mut m = [0u32; 5];
            let mut tt = 0u32;
            let mut off = 0;
            for i in 0..n {
                m[i] = src.take(b);
                tt |= src.take(TB[i]) << off;
                off += TB[i];
            }
            let tr = decode_trits(tt);
            for i in 0..n {
                out.push((tr[i] << b) | m[i]);
            }
            left -= n;
        }
    } else {
        const QB: [u32; 3] = [3, 2, 2];
        let mut left = count;
        while left > 0 {
            let n = left.min(3);
            let mut m = [0u32; 3];
            let mut qq = 0u32;
            let mut off = 0;
            for i in 0..n {
                m[i] = src.take(b);
                qq |= src.take(QB[i]) << off;
                off += QB[i];
            }
            let qu = decode_quints(qq);
            for i in 0..n {
                out.push((qu[i] << b) | m[i]);
            }
            left -= n;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Dequantisation
// ---------------------------------------------------------------------------------------------

fn replicate(v: u32, from: u32, to: u32) -> u32 {
    // Repeat the `from`-bit pattern from the top down until `to` bits are filled.
    let mut out = 0u32;
    let mut filled = 0;
    while filled < to {
        let take = from.min(to - filled);
        out |= (v >> (from - take)) << (to - filled - take);
        filled += take;
    }
    out
}

/// Endpoint ISE value -> 0..255 (spec C.2.14).
fn dequant_endpoint(val: u32, r: usize) -> u32 {
    let (nb, nt, nq) = RANGES[r];
    if nt == 0 && nq == 0 {
        return replicate(val, nb, 8);
    }
    let bits = val & ((1 << nb) - 1);
    let d = val >> nb;
    let b = (bits >> 1) & 1;
    let c = (bits >> 2) & 1;
    let dd = (bits >> 3) & 1;
    let e = (bits >> 4) & 1;
    let f = (bits >> 5) & 1;
    let a = if bits & 1 != 0 { 511 } else { 0 };
    let idx = (nb * 2 + nq) as usize - 2;
    let bb = match idx {
        2 => (b << 1) | (b << 2) | (b << 4) | (b << 8),
        3 => (b << 2) | (b << 3) | (b << 8),
        4 => b | (c << 1) | (b << 2) | (c << 3) | (b << 7) | (c << 8),
        5 => c | (b << 1) | (c << 2) | (b << 7) | (c << 8),
        6 => b | (c << 1) | (dd << 2) | (b << 6) | (c << 7) | (dd << 8),
        7 => c | (dd << 1) | (b << 6) | (c << 7) | (dd << 8),
        8 => dd | (e << 1) | (b << 5) | (c << 6) | (dd << 7) | (e << 8),
        9 => e | (b << 5) | (c << 6) | (dd << 7) | (e << 8),
        10 => f | (b << 4) | (c << 5) | (dd << 6) | (e << 7) | (f << 8),
        _ => 0,
    };
    const C: [u32; 11] = [204, 113, 93, 54, 44, 26, 22, 13, 11, 6, 5];
    let mut u = d * C[idx] + bb;
    u ^= a;
    (a & 0x80) | (u >> 2)
}

/// Weight value (bit-only ranges) -> 0..=64.
fn dequant_weight(val: u32, r: usize) -> u32 {
    let (nb, _, _) = RANGES[r];
    let u = replicate(val, nb, 6);
    if u > 32 {
        u + 1
    } else {
        u
    }
}

struct EpTables {
    /// per range: ISE value -> 0..255
    deq: Vec<Vec<u8>>,
    /// per range: 0..255 -> nearest ISE value
    quant: Vec<Vec<u8>>,
}

fn ep_tables() -> &'static EpTables {
    static T: OnceLock<EpTables> = OnceLock::new();
    T.get_or_init(|| {
        let mut deq = Vec::new();
        let mut quant = Vec::new();
        for r in 0..21 {
            if r < 4 {
                deq.push(Vec::new());
                quant.push(Vec::new());
                continue;
            }
            let n = range_levels(r) as usize;
            let d: Vec<u8> = (0..n).map(|v| dequant_endpoint(v as u32, r) as u8).collect();
            let mut q = vec![0u8; 256];
            for (v, slot) in q.iter_mut().enumerate() {
                let mut best = (0usize, i32::MAX);
                for (i, &dv) in d.iter().enumerate() {
                    let e = (i32::from(dv) - v as i32).abs();
                    if e < best.1 {
                        best = (i, e);
                    }
                }
                *slot = best.0 as u8;
            }
            deq.push(d);
            quant.push(q);
        }
        EpTables { deq, quant }
    })
}

// ---------------------------------------------------------------------------------------------
// Shared block geometry
// ---------------------------------------------------------------------------------------------

/// Infill description for one texel: four grid nodes and their weights (sum 16).
#[derive(Clone, Copy, Default)]
struct Infill {
    node: [u8; 4],
    w: [u8; 4],
}

fn infill_table(bx: usize, by: usize, wx: usize, wy: usize) -> Vec<Infill> {
    let ds = (1024 + (bx as u32 / 2)) / (bx as u32 - 1);
    let dt = (1024 + (by as u32 / 2)) / (by as u32 - 1);
    let mut out = Vec::with_capacity(bx * by);
    for t in 0..by as u32 {
        for s in 0..bx as u32 {
            let cs = ds * s;
            let ct = dt * t;
            let gs = (cs * (wx as u32 - 1) + 32) >> 6;
            let gt = (ct * (wy as u32 - 1) + 32) >> 6;
            let (js, fs) = (gs >> 4, gs & 15);
            let (jt, ft) = (gt >> 4, gt & 15);
            let w11 = (fs * ft + 8) >> 4;
            let w10 = ft - w11;
            let w01 = fs - w11;
            let w00 = (16 + w11) - fs - ft;
            let n = |x: u32, y: u32| ((x.min(wx as u32 - 1)) + (y.min(wy as u32 - 1)) * wx as u32) as u8;
            out.push(Infill {
                node: [n(js, jt), n(js + 1, jt), n(js, jt + 1), n(js + 1, jt + 1)],
                w: [w00 as u8, w01 as u8, w10 as u8, w11 as u8],
            });
        }
    }
    out
}

fn infill_cache(bx: usize, by: usize, wx: usize, wy: usize) -> &'static Vec<Infill> {
    static C: OnceLock<Vec<OnceLock<Vec<Infill>>>> = OnceLock::new();
    let all = C.get_or_init(|| (0..13 * 13 * 13 * 13).map(|_| OnceLock::new()).collect());
    let key = ((bx - 4) * 13 + (by - 4)) * 169 + (wx) * 13 + wy;
    let key = key.min(all.len() - 1);
    all[key].get_or_init(|| infill_table(bx, by, wx, wy))
}

fn cem_nvals(cem: u32) -> u32 {
    ((cem >> 2) + 1) * 2
}

// ---------------------------------------------------------------------------------------------
// Decoder
// ---------------------------------------------------------------------------------------------

/// Decode one block of footprint `bx` x `by` to row-major RGBA8. Unsupported or invalid encodings
/// decode to magenta (the spec's error colour) and return `false`.
pub fn decode_astc_block(block: &[u8; 16], bx: usize, by: usize, out: &mut [[u8; 4]]) -> bool {
    let n = bx * by;
    let err = |out: &mut [[u8; 4]]| {
        for p in out.iter_mut().take(n) {
            *p = [255, 0, 255, 255];
        }
        false
    };
    let v = u128::from_le_bytes(*block);
    let bm = (v & 0x7FF) as u32;
    // Void extent (LDR).
    if (v & 0x1FF) == 0x1FC {
        let hdr = ((v >> 9) & 1) != 0;
        if hdr {
            return err(out);
        }
        let c = |i: u32| ((v >> (64 + 16 * i)) & 0xFFFF) as u32;
        let px = [(c(0) >> 8) as u8, (c(1) >> 8) as u8, (c(2) >> 8) as u8, (c(3) >> 8) as u8];
        for p in out.iter_mut().take(n) {
            *p = px;
        }
        return true;
    }
    // Block mode (2D).
    let (wx, wy, wr, dual);
    {
        let a = (bm >> 5) & 3;
        let hbit = (bm >> 9) & 1;
        dual = (bm >> 10) & 1;
        let r;
        if bm & 3 != 0 {
            r = ((bm & 3) << 1) | ((bm >> 4) & 1);
            let b = (bm >> 7) & 3;
            let (x, y) = match (bm >> 2) & 3 {
                0 => (b + 4, a + 2),
                1 => (b + 8, a + 2),
                2 => (a + 2, b + 8),
                _ => {
                    let b1 = b & 1;
                    if bm & 0x100 != 0 {
                        (b1 + 2, a + 2)
                    } else {
                        (a + 2, b1 + 6)
                    }
                }
            };
            wx = x as usize;
            wy = y as usize;
            wr = (r, hbit);
        } else {
            let r2 = (bm >> 2) & 7;
            if r2 == 0 {
                return err(out);
            }
            let a2 = (bm >> 5) & 3;
            let (x, y, h);
            match (bm >> 7) & 3 {
                0 => {
                    x = 12;
                    y = a2 + 2;
                    h = hbit;
                }
                1 => {
                    x = a2 + 2;
                    y = 12;
                    h = hbit;
                }
                2 => {
                    x = a2 + 6;
                    y = ((bm >> 9) & 3) + 6;
                    h = 0;
                }
                _ => {
                    // 3: bits 5..6 select 6x10 / 10x6 / reserved
                    if (bm >> 5) & 3 == 0 {
                        x = 6;
                        y = 10;
                    } else if (bm >> 5) & 3 == 1 {
                        x = 10;
                        y = 6;
                    } else {
                        return err(out);
                    }
                    h = hbit;
                }
            }
            wx = x as usize;
            wy = y as usize;
            wr = (r2, h);
            if dual != 0 && (bm >> 7) & 3 == 2 {
                return err(out);
            }
        }
    }
    if dual != 0 {
        return err(out); // dual-plane is not produced or decoded here
    }
    const LOW: [usize; 8] = [99, 99, 0, 1, 2, 3, 4, 5];
    let ridx = if wr.1 == 0 {
        // levels 2,3,4,5,6,8 -> range indices 0,1,2,3,4,5
        LOW[wr.0 as usize]
    } else {
        // levels 10,12,16,20,24,32 -> range indices 6,7,8,9,10,11
        6 + LOW[wr.0 as usize]
    };
    if ridx >= 99 {
        return err(out);
    }
    let (wb, wt, wq) = RANGES[ridx];
    if wt != 0 || wq != 0 {
        return err(out); // trit/quint weights are not produced by this encoder
    }
    if wx > bx || wy > by || wx * wy > 64 {
        return err(out);
    }
    let nweights = wx * wy;
    let wbits = nweights as u32 * wb;
    if !(24..=96).contains(&wbits) {
        return err(out);
    }
    if (v >> 11) & 3 != 0 {
        return err(out); // multi-partition
    }
    let cem = ((v >> 13) & 0xF) as u32;
    if cem > 12 || cem & 3 != 0 {
        return err(out); // only direct LDR modes 0, 4, 8, 12
    }
    let nvals = cem_nvals(cem);
    let avail = 128 - 17 - wbits;
    let mut er = None;
    for r in (0..21).rev() {
        if ise_bits(nvals, r) <= avail {
            er = Some(r);
            break;
        }
    }
    let Some(er) = er.filter(|&r| r >= 4) else { return err(out) };
    let mut src = BitSrc { v, pos: 17 };
    let raw = ise_decode(nvals as usize, er, &mut src);
    let tabs = ep_tables();
    let vals: Vec<i32> = raw.iter().map(|&x| i32::from(tabs.deq[er][x as usize])).collect();
    let (e0, e1) = match cem {
        0 => ([vals[0], vals[0], vals[0], 255], [vals[1], vals[1], vals[1], 255]),
        4 => ([vals[0], vals[0], vals[0], vals[2]], [vals[1], vals[1], vals[1], vals[3]]),
        _ => {
            let rgba = cem == 12;
            let (c0, c1) = ([vals[0], vals[2], vals[4]], [vals[1], vals[3], vals[5]]);
            let (a0, a1) = if rgba { (vals[6], vals[7]) } else { (255, 255) };
            let (s0, s1) = (c0.iter().sum::<i32>(), c1.iter().sum::<i32>());
            if s1 >= s0 {
                ([c0[0], c0[1], c0[2], a0], [c1[0], c1[1], c1[2], a1])
            } else {
                let bc = |c: [i32; 3]| [(c[0] + c[2]) >> 1, (c[1] + c[2]) >> 1, c[2]];
                let (b1, b0) = (bc(c1), bc(c0));
                ([b1[0], b1[1], b1[2], a1], [b0[0], b0[1], b0[2], a0])
            }
        }
    };
    // Weights: stored reversed from the top of the block.
    let rev = v.reverse_bits();
    let mut wsrc = BitSrc { v: rev, pos: 0 };
    let wq_vals: Vec<u32> = (0..nweights).map(|_| wsrc.take(wb)).collect();
    let wgrid: Vec<u32> = wq_vals.iter().map(|&q| dequant_weight(q, ridx)).collect();
    let inf = infill_cache(bx, by, wx, wy);
    for i in 0..n {
        let f = &inf[i];
        let mut w = 8u32;
        for k in 0..4 {
            w += wgrid[f.node[k] as usize] * u32::from(f.w[k]);
        }
        let w = (w >> 4) as i32;
        let mut px = [0u8; 4];
        for c in 0..4 {
            let c0 = (e0[c] << 8) | e0[c];
            let c1 = (e1[c] << 8) | e1[c];
            px[c] = ((c0 * (64 - w) + c1 * w + 32) >> 6 >> 8) as u8;
        }
        out[i] = px;
    }
    true
}

/// Decode an ASTC LDR image to RGBA8. Blocks that fail to decode come out magenta.
pub fn decode_astc(w: u32, h: u32, bx: usize, by: usize, data: &[u8]) -> Vec<u8> {
    let (w, h) = (w.max(1) as usize, h.max(1) as usize);
    let (nbx, nby) = (w.div_ceil(bx), h.div_ceil(by));
    let mut out = vec![0u8; w * h * 4];
    let mut tmp = vec![[0u8; 4]; bx * by];
    for j in 0..nby {
        for i in 0..nbx {
            let off = (j * nbx + i) * 16;
            let Some(s) = data.get(off..off + 16) else { continue };
            let mut raw = [0u8; 16];
            raw.copy_from_slice(s);
            decode_astc_block(&raw, bx, by, &mut tmp);
            for y in 0..by {
                let py = j * by + y;
                if py >= h {
                    break;
                }
                for x in 0..bx {
                    let px = i * bx + x;
                    if px >= w {
                        break;
                    }
                    out[(py * w + px) * 4..][..4].copy_from_slice(&tmp[y * bx + x]);
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Encoder
// ---------------------------------------------------------------------------------------------

/// What an ASTC block stores.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AstcKind {
    /// RGB colour, alpha ignored (255).
    Rgb,
    /// RGB plus alpha.
    Rgba,
    /// Two channels (R, G of the source) as luminance + alpha: tangent-space normals.
    Normal,
}

const GRIDS_4X4: &[(usize, usize, u32)] = &[(4, 4, 2), (4, 4, 3), (4, 4, 4)];
const GRIDS_6X6: &[(usize, usize, u32)] = &[(6, 5, 1), (6, 5, 2), (5, 5, 2), (5, 5, 3), (4, 4, 3), (4, 4, 4), (5, 4, 3)];
const GRIDS_8X8: &[(usize, usize, u32)] = &[(7, 5, 1), (7, 5, 2), (6, 5, 2), (5, 5, 2), (5, 5, 3), (4, 4, 3), (5, 4, 2), (4, 4, 4)];

fn grids_for(bx: usize, by: usize) -> &'static [(usize, usize, u32)] {
    match bx * by {
        0..=19 => GRIDS_4X4,
        20..=49 => GRIDS_6X6,
        _ => GRIDS_8X8,
    }
}

fn weight_range_index(wbits: u32) -> usize {
    match wbits {
        1 => 0,
        2 => 2,
        3 => 5,
        4 => 8,
        _ => 11,
    }
}

/// `(R, H)` block-mode fields of a bit-only weight range.
fn mode_rh(ridx: usize) -> (u32, u32) {
    match ridx {
        0 => (2, 0),
        2 => (4, 0),
        5 => (7, 0),
        8 => (4, 1),
        _ => (7, 1),
    }
}

struct Trial {
    err: u64,
    bits: u128,
}

fn clampf(x: f32) -> f32 {
    x.clamp(0.0, 255.0)
}

/// Encode one block (`bx * by` texels of RGBA8, row-major).
pub fn encode_astc_block(px: &[[u8; 4]], bx: usize, by: usize, kind: AstcKind, quality: TexQuality) -> [u8; 16] {
    let n = bx * by;
    // Solid colour: void extent.
    let solid = match kind {
        AstcKind::Normal => px.iter().all(|p| p[0] == px[0][0] && p[1] == px[0][1]),
        AstcKind::Rgb => px.iter().all(|p| p[..3] == px[0][..3]),
        AstcKind::Rgba => px.iter().all(|p| *p == px[0]),
    };
    if solid {
        let c = px[0];
        let (r, g, b, a) = match kind {
            AstcKind::Normal => (c[0], c[0], c[0], c[1]),
            AstcKind::Rgb => (c[0], c[1], c[2], 255),
            AstcKind::Rgba => (c[0], c[1], c[2], c[3]),
        };
        let mut v: u128 = 0x1FC | (3 << 10) | ((0x1FFFu128) << 12) | ((0x1FFFu128) << 25) | ((0x1FFFu128) << 38) | ((0x1FFFu128) << 51);
        for (i, ch) in [r, g, b, a].iter().enumerate() {
            v |= (u128::from(*ch) * 257) << (64 + 16 * i);
        }
        return v.to_le_bytes();
    }
    // Working copy: channels the mode stores, as i32 quads.
    let (cem, nch) = match kind {
        AstcKind::Normal => (4u32, 2usize),
        AstcKind::Rgb => (8, 3),
        AstcKind::Rgba => (12, 4),
    };
    let mut work = [[0i32; 4]; 144];
    for i in 0..n {
        let p = px[i];
        work[i] = match kind {
            AstcKind::Normal => [i32::from(p[0]), i32::from(p[1]), 0, 0],
            AstcKind::Rgb => [i32::from(p[0]), i32::from(p[1]), i32::from(p[2]), 255],
            AstcKind::Rgba => [i32::from(p[0]), i32::from(p[1]), i32::from(p[2]), i32::from(p[3])],
        };
    }
    let work = &work[..n];
    let (refine, grid_limit) = match quality {
        TexQuality::Fast => (1, 3usize),
        TexQuality::Normal => (2, usize::MAX),
        TexQuality::Slow => (3, usize::MAX),
    };
    let mut best: Option<Trial> = None;
    let (f0, f1) = fit_endpoints_pub(work, nch, 3, refine);
    let tabs = ep_tables();
    for (gi, &(wx, wy, wb)) in grids_for(bx, by).iter().enumerate() {
        if gi >= grid_limit {
            break;
        }
        let nweights = wx * wy;
        let wbits = nweights as u32 * wb;
        if !(24..=96).contains(&wbits) {
            continue;
        }
        let nvals = cem_nvals(cem);
        let avail = 128 - 17 - wbits;
        let Some(er) = (0..21).rev().find(|&r| ise_bits(nvals, r) <= avail) else { continue };
        if er < 8 {
            continue;
        }
        let inf = infill_cache(bx, by, wx, wy);
        let wr_idx = weight_range_index(wb);
        let wlevels = 1u32 << wb;
        let wtab: Vec<i32> = (0..wlevels).map(|q| dequant_weight(q, wr_idx) as i32).collect();
        let (mut e0f, mut e1f) = (f0, f1);
        for round in 0..=refine.min(2) {
            // Quantise endpoints.
            let q = |v: f32| -> (u32, i32) {
                let s = u32::from(tabs.quant[er][clampf(v).round() as usize]);
                (s, i32::from(tabs.deq[er][s as usize]))
            };
            let mut qv = [0u32; 8];
            let mut dv = [[0i32; 4]; 2];
            for c in 0..nch {
                let (s0, d0) = q(e0f[c]);
                let (s1, d1) = q(e1f[c]);
                qv[c * 2] = s0;
                qv[c * 2 + 1] = s1;
                dv[0][c] = d0;
                dv[1][c] = d1;
            }
            // Normal: values are [l0, l1, a0, a1] which matches the c*2 layout of channels (x, y).
            // RGB(A): [r0, r1, g0, g1, b0, b1, a0, a1] likewise.
            let mut swapped = false;
            if cem >= 8 {
                let s0: i32 = dv[0][..3].iter().sum();
                let s1: i32 = dv[1][..3].iter().sum();
                if s1 < s0 {
                    swapped = true;
                    dv.swap(0, 1);
                    for c in 0..nch {
                        qv.swap(c * 2, c * 2 + 1);
                    }
                }
            }
            // Ideal per-texel weights along the dequantised line.
            let mut axis = [0.0f32; 4];
            let mut den = 0.0f32;
            for c in 0..nch {
                axis[c] = (dv[1][c] - dv[0][c]) as f32;
                den += axis[c] * axis[c];
            }
            let inv = if den > 0.0 { 1.0 / den } else { 0.0 };
            let mut tt = [0.0f32; 144];
            for i in 0..n {
                let mut t = 0.0;
                for c in 0..nch {
                    t += (work[i][c] - dv[0][c]) as f32 * axis[c];
                }
                tt[i] = (t * inv).clamp(0.0, 1.0);
            }
            // Grid weights: influence-weighted average of the texel weights.
            let mut num = [0.0f32; 64];
            let mut dn = [0.0f32; 64];
            for i in 0..n {
                let f = &inf[i];
                for k in 0..4 {
                    let w = f32::from(f.w[k]);
                    num[f.node[k] as usize] += w * tt[i];
                    dn[f.node[k] as usize] += w;
                }
            }
            let mut wq = [0u32; 64];
            let mut wd = [0i32; 64];
            for g in 0..nweights {
                let t = if dn[g] > 0.0 { num[g] / dn[g] } else { 0.0 };
                let mut bq = (0u32, f32::MAX);
                let target = t * 64.0;
                for (qi, &wv) in wtab.iter().enumerate() {
                    let d = (wv as f32 - target).abs();
                    if d < bq.1 {
                        bq = (qi as u32, d);
                    }
                }
                wq[g] = bq.0;
                wd[g] = wtab[bq.0 as usize];
            }
            // Error by decoding.
            let mut err = 0u64;
            let mut wtex = [0i32; 144];
            for i in 0..n {
                let f = &inf[i];
                let mut w = 8u32;
                for k in 0..4 {
                    w += wd[f.node[k] as usize] as u32 * u32::from(f.w[k]);
                }
                let w = (w >> 4) as i32;
                wtex[i] = w;
                for c in 0..nch {
                    let c0 = (dv[0][c] << 8) | dv[0][c];
                    let c1 = (dv[1][c] << 8) | dv[1][c];
                    let d = (((c0 * (64 - w) + c1 * w + 32) >> 6) >> 8) - work[i][c];
                    err += (d * d) as u64;
                }
            }
            if best.as_ref().is_none_or(|b| err < b.err) {
                // Assemble the block.
                let mut sink = BitSink { v: 0, pos: 0 };
                let (r, h) = mode_rh(wr_idx);
                let bm = ((r >> 1) & 3) | ((r & 1) << 4) | ((wy as u32 - 2) << 5) | ((wx as u32 - 4) << 7) | (h << 9);
                sink.put(bm, 11);
                sink.put(0, 2);
                sink.put(cem, 4);
                let vals: Vec<u32> = (0..nvals as usize).map(|i| qv[i]).collect();
                ise_encode(&vals, er, &mut sink);
                let mut v = sink.v;
                // Weights, reversed from the top.
                let mut ws = BitSink { v: 0, pos: 0 };
                for g in 0..nweights {
                    ws.put(wq[g], wb);
                }
                let rev = ws.v.reverse_bits();
                v |= rev;
                best = Some(Trial { err, bits: v });
            }
            if round == refine.min(2) {
                break;
            }
            // Refine the float endpoints from the infilled weights (least squares).
            let (mut a00, mut a01, mut a11) = (0.0f32, 0.0f32, 0.0f32);
            let mut b0 = [0.0f32; 4];
            let mut b1 = [0.0f32; 4];
            for i in 0..n {
                let mut w1 = wtex[i] as f32 / 64.0;
                if swapped {
                    w1 = 1.0 - w1;
                }
                let w0 = 1.0 - w1;
                a00 += w0 * w0;
                a01 += w0 * w1;
                a11 += w1 * w1;
                for c in 0..nch {
                    let val = work[i][c] as f32;
                    b0[c] += w0 * val;
                    b1[c] += w1 * val;
                }
            }
            let det = a00 * a11 - a01 * a01;
            if det.abs() < 1e-3 {
                break;
            }
            let id = 1.0 / det;
            for c in 0..nch {
                e0f[c] = clampf((a11 * b0[c] - a01 * b1[c]) * id);
                e1f[c] = clampf((a00 * b1[c] - a01 * b0[c]) * id);
            }
            // After the swap bookkeeping above the stored orientation is (e0, e1) again.
            let _ = swapped;
        }
    }
    match best {
        Some(b) => b.bits.to_le_bytes(),
        None => [0u8; 16],
    }
}

/// Encode an RGBA8 image to ASTC with footprint `bx` x `by`.
pub fn encode_astc(w: u32, h: u32, rgba: &[u8], bx: usize, by: usize, kind: AstcKind, quality: TexQuality) -> Vec<u8> {
    let (w, h) = (w.max(1) as usize, h.max(1) as usize);
    let (nbx, nby) = (w.div_ceil(bx), h.div_ceil(by));
    let mut out = vec![0u8; nbx * nby * 16];
    let mut blk = vec![[0u8; 4]; bx * by];
    for j in 0..nby {
        for i in 0..nbx {
            for y in 0..by {
                let sy = (j * by + y).min(h - 1);
                for x in 0..bx {
                    let sx = (i * bx + x).min(w - 1);
                    let s = (sy * w + sx) * 4;
                    blk[y * bx + x].copy_from_slice(&rgba[s..s + 4]);
                }
            }
            let e = encode_astc_block(&blk, bx, by, kind, quality);
            out[(j * nbx + i) * 16..][..16].copy_from_slice(&e);
        }
    }
    out
}
