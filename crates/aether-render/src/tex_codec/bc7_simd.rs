//! Mode-6 index assignment kernels: the same function in scalar, SSE2 and AVX2 form.
//!
//! All three evaluate the squared RGBA error of every texel against all 16 palette entries and pick the
//! lowest error, the lowest index on ties, so they return identical bytes. The vector paths are chosen at
//! run time (`is_x86_feature_detected!`); everything else, and every non-x86 target, uses the scalar one.

use super::W4;

type Px = [i32; 4];

/// Palette entry `k` of the endpoint pair, as the BC7 decoder interpolates it (4-bit index weights).
#[inline]
fn palette(q0: &[i32; 4], q1: &[i32; 4]) -> [[i32; 4]; 16] {
    let mut pal = [[0i32; 4]; 16];
    for (k, entry) in pal.iter_mut().enumerate() {
        for c in 0..4 {
            entry[c] = (q0[c] * 64 + 32 + W4[k] * (q1[c] - q0[c])) >> 6;
        }
    }
    pal
}

/// Reference implementation.
pub(super) fn assign16_scalar(px: &[Px], q0: &[i32; 4], q1: &[i32; 4], bail: u32) -> (u32, [u8; 16]) {
    let pal = palette(q0, q1);
    let mut idx = [0u8; 16];
    let mut total = 0u32;
    for (i, p) in px.iter().enumerate() {
        let (mut be, mut bk) = (u32::MAX, 0u8);
        for (k, e) in pal.iter().enumerate() {
            let (a, b, c, d) = (p[0] - e[0], p[1] - e[1], p[2] - e[2], p[3] - e[3]);
            let err = (a * a + b * b + c * c + d * d) as u32;
            if err < be {
                be = err;
                bk = k as u8;
            }
        }
        idx[i] = bk;
        total += be;
    }
    if total >= bail {
        (u32::MAX, idx)
    } else {
        (total, idx)
    }
}

/// Error of coding `px` with fixed indices `idx` under the endpoints (no re-assignment); `u32::MAX`
/// once it reaches `bail`.
pub(super) fn error_fixed16_scalar(px: &[Px], idx: &[u8; 16], q0: &[i32; 4], q1: &[i32; 4], bail: u32) -> u32 {
    let mut total = 0u32;
    for (p, &k) in px.iter().zip(idx) {
        let w = W4[k as usize];
        let mut e = 0i32;
        for c in 0..4 {
            let v = (q0[c] * 64 + 32 + w * (q1[c] - q0[c])) >> 6;
            let d = p[c] - v;
            e += d * d;
        }
        total += e as u32;
    }
    if total >= bail {
        u32::MAX
    } else {
        total
    }
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::{palette, Px};
    use std::arch::x86_64::*;

    /// SSE2: errors of all 16 entries per texel with `pmaddwd`, scalar arg-min over the 16 results.
    #[target_feature(enable = "sse2")]
    pub(super) unsafe fn assign16_sse2(px: &[Px], q0: &[i32; 4], q1: &[i32; 4], bail: u32) -> (u32, [u8; 16]) {
        let pal = palette(q0, q1);
        let mut pal16 = [0i16; 64];
        for (k, e) in pal.iter().enumerate() {
            for c in 0..4 {
                pal16[k * 4 + c] = e[c] as i16;
            }
        }
        let mut regs = [_mm_setzero_si128(); 8];
        for (j, r) in regs.iter_mut().enumerate() {
            *r = _mm_loadu_si128(pal16.as_ptr().add(j * 8) as *const __m128i);
        }
        let mut idx = [0u8; 16];
        let mut total = 0u32;
        for (i, p) in px.iter().enumerate() {
            let pv = _mm_set1_epi64x(i64::from(p[0] as u16) | (i64::from(p[1] as u16) << 16) | (i64::from(p[2] as u16) << 32) | (i64::from(p[3] as u16) << 48));
            let mut errs = [0u32; 16];
            for (j, r) in regs.iter().enumerate() {
                let d = _mm_sub_epi16(pv, *r);
                let m = _mm_madd_epi16(d, d); // [e0.rg, e0.ba, e1.rg, e1.ba]
                let s = _mm_add_epi32(m, _mm_srli_epi64(m, 32)); // entry sums in lanes 0 and 2
                errs[j * 2] = _mm_cvtsi128_si32(s) as u32;
                errs[j * 2 + 1] = _mm_cvtsi128_si32(_mm_srli_si128(s, 8)) as u32;
            }
            let (mut be, mut bk) = (u32::MAX, 0u8);
            for (k, &e) in errs.iter().enumerate() {
                if e < be {
                    be = e;
                    bk = k as u8;
                }
            }
            idx[i] = bk;
            total += be;
        }
        if total >= bail {
            (u32::MAX, idx)
        } else {
            (total, idx)
        }
    }

    /// AVX2: two texels per register; the squared errors of all 16 texels are summed in vector lanes.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn error_fixed16_avx2(px: &[Px], idx: &[u8; 16], q0: &[i32; 4], q1: &[i32; 4], bail: u32) -> u32 {
        let base = _mm256_setr_epi32(q0[0] * 64 + 32, q0[1] * 64 + 32, q0[2] * 64 + 32, q0[3] * 64 + 32, q0[0] * 64 + 32, q0[1] * 64 + 32, q0[2] * 64 + 32, q0[3] * 64 + 32);
        let d = _mm256_setr_epi32(q1[0] - q0[0], q1[1] - q0[1], q1[2] - q0[2], q1[3] - q0[3], q1[0] - q0[0], q1[1] - q0[1], q1[2] - q0[2], q1[3] - q0[3]);
        let mut acc = _mm256_setzero_si256();
        let n = px.len().min(16);
        let mut i = 0;
        while i + 2 <= n {
            let p = _mm256_loadu_si256(px.as_ptr().add(i) as *const __m256i);
            let (wa, wb) = (super::super::W4[idx[i] as usize], super::super::W4[idx[i + 1] as usize]);
            let w = _mm256_setr_epi32(wa, wa, wa, wa, wb, wb, wb, wb);
            let v = _mm256_srai_epi32(_mm256_add_epi32(base, _mm256_mullo_epi32(w, d)), 6);
            let diff = _mm256_sub_epi32(p, v);
            acc = _mm256_add_epi32(acc, _mm256_mullo_epi32(diff, diff));
            i += 2;
        }
        let lo = _mm_add_epi32(_mm256_castsi256_si128(acc), _mm256_extracti128_si256(acc, 1));
        let lo = _mm_add_epi32(lo, _mm_shuffle_epi32(lo, 0b01_00_11_10));
        let lo = _mm_add_epi32(lo, _mm_shuffle_epi32(lo, 0b10_11_00_01));
        let mut total = _mm_cvtsi128_si32(lo) as u32;
        while i < n {
            let w = super::super::W4[idx[i] as usize];
            for c in 0..4 {
                let v = (q0[c] * 64 + 32 + w * (q1[c] - q0[c])) >> 6;
                let df = px[i][c] - v;
                total += (df * df) as u32;
            }
            i += 1;
        }
        if total >= bail {
            u32::MAX
        } else {
            total
        }
    }

    /// AVX2: eight errors per `vphaddd`, keyed `(error << 4) | entry` so one `vpminud` chain finds the
    /// lowest error and, on ties, the lowest entry.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn assign16_avx2(px: &[Px], q0: &[i32; 4], q1: &[i32; 4], bail: u32) -> (u32, [u8; 16]) {
        let pal = palette(q0, q1);
        let mut pal16 = [0i16; 64];
        for (k, e) in pal.iter().enumerate() {
            for c in 0..4 {
                pal16[k * 4 + c] = e[c] as i16;
            }
        }
        let p0 = _mm256_loadu_si256(pal16.as_ptr() as *const __m256i); // entries 0..4
        let p1 = _mm256_loadu_si256(pal16.as_ptr().add(16) as *const __m256i); // 4..8
        let p2 = _mm256_loadu_si256(pal16.as_ptr().add(32) as *const __m256i); // 8..12
        let p3 = _mm256_loadu_si256(pal16.as_ptr().add(48) as *const __m256i); // 12..16
        // hadd(m0, m1) lanes: [e0 e1 e4 e5 | e2 e3 e6 e7]; hadd(m2, m3): [e8 e9 e12 e13 | e10 e11 e14 e15]
        let ids_a = _mm256_setr_epi32(0, 1, 4, 5, 2, 3, 6, 7);
        let ids_b = _mm256_setr_epi32(8, 9, 12, 13, 10, 11, 14, 15);
        let mut idx = [0u8; 16];
        let mut total = 0u32;
        for (i, p) in px.iter().enumerate() {
            let pv = _mm256_set1_epi64x(i64::from(p[0] as u16) | (i64::from(p[1] as u16) << 16) | (i64::from(p[2] as u16) << 32) | (i64::from(p[3] as u16) << 48));
            let sq = |pal: __m256i| {
                let d = _mm256_sub_epi16(pv, pal);
                _mm256_madd_epi16(d, d)
            };
            let a = _mm256_hadd_epi32(sq(p0), sq(p1));
            let b = _mm256_hadd_epi32(sq(p2), sq(p3));
            let ka = _mm256_or_si256(_mm256_slli_epi32(a, 4), ids_a);
            let kb = _mm256_or_si256(_mm256_slli_epi32(b, 4), ids_b);
            let m = _mm256_min_epu32(ka, kb);
            let m = _mm_min_epu32(_mm256_castsi256_si128(m), _mm256_extracti128_si256(m, 1));
            let m = _mm_min_epu32(m, _mm_shuffle_epi32(m, 0b01_00_11_10));
            let m = _mm_min_epu32(m, _mm_shuffle_epi32(m, 0b10_11_00_01));
            let key = _mm_cvtsi128_si32(m) as u32;
            idx[i] = (key & 15) as u8;
            total += key >> 4;
        }
        if total >= bail {
            (u32::MAX, idx)
        } else {
            (total, idx)
        }
    }
}

/// Which kernel `assign16` uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Path {
    Scalar,
    Sse2,
    Avx2,
}

/// The fastest kernel this CPU supports.
pub fn best_path() -> Path {
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            return Path::Avx2;
        }
        if std::arch::is_x86_feature_detected!("sse2") {
            return Path::Sse2;
        }
    }
    Path::Scalar
}

/// Run one specific kernel (`None` when this CPU lacks it); used by the equality tests.
pub fn assign16_on(path: Path, px: &[Px], q0: &[i32; 4], q1: &[i32; 4], bail: u32) -> Option<(u32, [u8; 16])> {
    match path {
        Path::Scalar => Some(assign16_scalar(px, q0, q1, bail)),
        #[cfg(target_arch = "x86_64")]
        Path::Sse2 if std::arch::is_x86_feature_detected!("sse2") => Some(unsafe { x86::assign16_sse2(px, q0, q1, bail) }),
        #[cfg(target_arch = "x86_64")]
        Path::Avx2 if std::arch::is_x86_feature_detected!("avx2") => Some(unsafe { x86::assign16_avx2(px, q0, q1, bail) }),
        _ => None,
    }
}

/// The kernel in use: the fastest this CPU supports, unless `AETHER_TEX_SIMD=scalar|sse2|avx2` asks for
/// a slower one (benchmarks and tests of the fallbacks). Read once.
fn chosen() -> Path {
    static CHOSEN: std::sync::OnceLock<Path> = std::sync::OnceLock::new();
    *CHOSEN.get_or_init(|| {
        let best = best_path();
        match std::env::var("AETHER_TEX_SIMD").ok().as_deref() {
            Some("scalar") => Path::Scalar,
            Some("sse2") if best != Path::Scalar => Path::Sse2,
            _ => best,
        }
    })
}

/// Run one specific fixed-index error kernel (`None` when unavailable).
pub fn error_fixed16_on(path: Path, px: &[Px], idx: &[u8; 16], q0: &[i32; 4], q1: &[i32; 4], bail: u32) -> Option<u32> {
    match path {
        Path::Scalar | Path::Sse2 => Some(error_fixed16_scalar(px, idx, q0, q1, bail)),
        #[cfg(target_arch = "x86_64")]
        Path::Avx2 if std::arch::is_x86_feature_detected!("avx2") => Some(unsafe { x86::error_fixed16_avx2(px, idx, q0, q1, bail) }),
        _ => None,
    }
}

/// Fixed-index error, dispatching like `assign16` (SSE2 shares the scalar loop, which the compiler
/// already vectorises well for four i32 lanes).
#[inline]
pub(super) fn error_fixed16(px: &[Px], idx: &[u8; 16], q0: &[i32; 4], q1: &[i32; 4], bail: u32) -> u32 {
    match chosen() {
        #[cfg(target_arch = "x86_64")]
        Path::Avx2 => unsafe { x86::error_fixed16_avx2(px, idx, q0, q1, bail) },
        _ => error_fixed16_scalar(px, idx, q0, q1, bail),
    }
}

/// Dispatching entry used by the encoder.
#[inline]
pub(super) fn assign16(px: &[Px], q0: &[i32; 4], q1: &[i32; 4], bail: u32) -> (u32, [u8; 16]) {
    match chosen() {
        #[cfg(target_arch = "x86_64")]
        Path::Avx2 => unsafe { x86::assign16_avx2(px, q0, q1, bail) },
        #[cfg(target_arch = "x86_64")]
        Path::Sse2 => unsafe { x86::assign16_sse2(px, q0, q1, bail) },
        _ => assign16_scalar(px, q0, q1, bail),
    }
}
