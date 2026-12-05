//! Ed25519 verification (pure Rust, RFC 8032) plus the small codecs the signing paths share.
//!
//! This is the verifier that used to live in `aether-host/src/license.rs`; it was moved here so
//! plugin-package signing (see [`super::package`]) and licence leases share one audited
//! implementation. `aether-host::license` re-exports every public item.
//!
//! Signing ([`ed25519_sign`]) exists for packaging tools and tests. It is deterministic RFC 8032
//! but its scalar multiplication is not constant-time: sign on a trusted build machine, never in
//! a context where an attacker can time it.

use sha2::{Digest, Sha512};

// ============================================================================
// Pure-Rust RFC 8032 Ed25519 Verification (using `sha2::Sha512`)
// ============================================================================

const MASK51: u64 = (1u64 << 51) - 1;

/// Field element in GF(2^255 - 19), radix 2^51.
#[derive(Clone, Copy, Debug)]
struct Fe([u64; 5]);

impl Fe {
    const ZERO: Self = Self([0, 0, 0, 0, 0]);
    const ONE: Self = Self([1, 0, 0, 0, 0]);

    /// Curve parameter d = -121665 / 121666 mod p.
    const EDWARDS_D: Self = Self([
        929955233495203,
        466365720129213,
        1662059464998953,
        2033849074728123,
        1442794654840575,
    ]);

    /// 2 * d mod p.
    const EDWARDS_2D: Self = Self([
        1859910466990425,
        932731440258426,
        1072319116312658,
        1815898335770999,
        633789495995903,
    ]);

    /// sqrt(-1) = 2^((p - 1) / 4) mod p.
    const SQRT_M1: Self = Self([
        1718705420411056,
        234908883556509,
        2233514472574048,
        2117202627021982,
        765476049583133,
    ]);

    #[inline]
    fn carry_reduce(mut h: [u64; 5]) -> Self {
        for _ in 0..2 {
            let c0 = h[0] >> 51;
            h[0] &= MASK51;
            h[1] += c0;
            let c1 = h[1] >> 51;
            h[1] &= MASK51;
            h[2] += c1;
            let c2 = h[2] >> 51;
            h[2] &= MASK51;
            h[3] += c2;
            let c3 = h[3] >> 51;
            h[3] &= MASK51;
            h[4] += c3;
            let c4 = h[4] >> 51;
            h[4] &= MASK51;
            h[0] += c4 * 19;
        }
        Self(h)
    }

    fn from_bytes(b: &[u8; 32]) -> Self {
        let l0 = u64::from_le_bytes(b[0..8].try_into().unwrap());
        let l1 = u64::from_le_bytes(b[8..16].try_into().unwrap());
        let l2 = u64::from_le_bytes(b[16..24].try_into().unwrap());
        let l3 = u64::from_le_bytes(b[24..32].try_into().unwrap());

        let h0 = l0 & MASK51;
        let h1 = ((l0 >> 51) | (l1 << 13)) & MASK51;
        let h2 = ((l1 >> 38) | (l2 << 26)) & MASK51;
        let h3 = ((l2 >> 25) | (l3 << 39)) & MASK51;
        let h4 = (l3 >> 12) & MASK51;
        Self([h0, h1, h2, h3, h4])
    }

    fn to_bytes(self) -> [u8; 32] {
        let mut h = Self::carry_reduce(self.0).0;
        let mut q = (h[0] + 19) >> 51;
        q = (h[1] + q) >> 51;
        q = (h[2] + q) >> 51;
        q = (h[3] + q) >> 51;
        q = (h[4] + q) >> 51;

        h[0] += 19 * q;
        let c0 = h[0] >> 51;
        h[0] &= MASK51;
        h[1] += c0;
        let c1 = h[1] >> 51;
        h[1] &= MASK51;
        h[2] += c1;
        let c2 = h[2] >> 51;
        h[2] &= MASK51;
        h[3] += c2;
        let c3 = h[3] >> 51;
        h[3] &= MASK51;
        h[4] += c3;
        h[4] &= MASK51;

        let l0 = h[0] | (h[1] << 51);
        let l1 = (h[1] >> 13) | (h[2] << 38);
        let l2 = (h[2] >> 26) | (h[3] << 25);
        let l3 = (h[3] >> 39) | (h[4] << 12);

        let mut out = [0u8; 32];
        out[0..8].copy_from_slice(&l0.to_le_bytes());
        out[8..16].copy_from_slice(&l1.to_le_bytes());
        out[16..24].copy_from_slice(&l2.to_le_bytes());
        out[24..32].copy_from_slice(&l3.to_le_bytes());
        out
    }

    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self::carry_reduce([
            self.0[0] + rhs.0[0],
            self.0[1] + rhs.0[1],
            self.0[2] + rhs.0[2],
            self.0[3] + rhs.0[3],
            self.0[4] + rhs.0[4],
        ])
    }

    #[inline]
    fn sub(self, rhs: Self) -> Self {
        // Add 4*p to prevent underflow for reduced or slightly unreduced inputs.
        const P4_0: u64 = (1u64 << 53) - 76;
        const P4_1: u64 = (1u64 << 53) - 4;
        Self::carry_reduce([
            self.0[0] + P4_0 - rhs.0[0],
            self.0[1] + P4_1 - rhs.0[1],
            self.0[2] + P4_1 - rhs.0[2],
            self.0[3] + P4_1 - rhs.0[3],
            self.0[4] + P4_1 - rhs.0[4],
        ])
    }

    #[inline]
    fn neg(self) -> Self {
        Self::ZERO.sub(self)
    }

    fn mul(self, rhs: Self) -> Self {
        let a0 = self.0[0] as u128;
        let a1 = self.0[1] as u128;
        let a2 = self.0[2] as u128;
        let a3 = self.0[3] as u128;
        let a4 = self.0[4] as u128;

        let b0 = rhs.0[0] as u128;
        let b1 = rhs.0[1] as u128;
        let b2 = rhs.0[2] as u128;
        let b3 = rhs.0[3] as u128;
        let b4 = rhs.0[4] as u128;

        let b1_19 = b1 * 19;
        let b2_19 = b2 * 19;
        let b3_19 = b3 * 19;
        let b4_19 = b4 * 19;

        let mut t0 = a0 * b0 + a1 * b4_19 + a2 * b3_19 + a3 * b2_19 + a4 * b1_19;
        let mut t1 = a0 * b1 + a1 * b0 + a2 * b4_19 + a3 * b3_19 + a4 * b2_19;
        let mut t2 = a0 * b2 + a1 * b1 + a2 * b0 + a3 * b4_19 + a4 * b3_19;
        let mut t3 = a0 * b3 + a1 * b2 + a2 * b1 + a3 * b0 + a4 * b4_19;
        let mut t4 = a0 * b4 + a1 * b3 + a2 * b2 + a3 * b1 + a4 * b0;

        let r0 = (t0 as u64) & MASK51;
        t1 += t0 >> 51;
        let r1 = (t1 as u64) & MASK51;
        t2 += t1 >> 51;
        let r2 = (t2 as u64) & MASK51;
        t3 += t2 >> 51;
        let r3 = (t3 as u64) & MASK51;
        t4 += t3 >> 51;
        let r4 = (t4 as u64) & MASK51;
        t0 = (r0 as u128) + (t4 >> 51) * 19;
        let r0 = (t0 as u64) & MASK51;
        let r1 = r1 + ((t0 >> 51) as u64);

        Self::carry_reduce([r0, r1, r2, r3, r4])
    }

    #[inline]
    fn sq(self) -> Self {
        self.mul(self)
    }

    /// Compute `self^((p - 5) / 8) = self^(2^252 - 3)` using standard addition chain.
    fn pow22523(self) -> Self {
        let mut t0 = self.sq();
        let mut t1 = t0.sq().sq();
        t1 = self.mul(t1);
        t0 = t0.mul(t1);
        let t0 = t0.sq();
        let t0 = t1.mul(t0);
        let mut t1 = t0.sq();
        for _ in 1..5 {
            t1 = t1.sq();
        }
        let t0 = t1.mul(t0);
        let mut t1 = t0.sq();
        for _ in 1..10 {
            t1 = t1.sq();
        }
        let t1 = t1.mul(t0);
        let mut t2 = t1.sq();
        for _ in 1..20 {
            t2 = t2.sq();
        }
        let t1 = t2.mul(t1);
        let mut t1 = t1.sq();
        for _ in 1..10 {
            t1 = t1.sq();
        }
        let t0 = t1.mul(t0);
        let mut t1 = t0.sq();
        for _ in 1..50 {
            t1 = t1.sq();
        }
        let t1 = t1.mul(t0);
        let mut t2 = t1.sq();
        for _ in 1..100 {
            t2 = t2.sq();
        }
        let t1 = t2.mul(t1);
        let mut t1 = t1.sq();
        for _ in 1..50 {
            t1 = t1.sq();
        }
        let t0 = t1.mul(t0);
        let t0 = t0.sq().sq();
        t0.mul(self)
    }

    /// Compute `self^(p - 2) mod p` (multiplicative inverse for nonzero `self`).
    fn invert(self) -> Self {
        let mut t0 = self.sq();
        let mut t1 = t0.sq().sq();
        t1 = self.mul(t1);
        t0 = t0.mul(t1);
        let t2 = t0.sq();
        t1 = t1.mul(t2);
        let mut t2 = t1.sq();
        for _ in 1..5 {
            t2 = t2.sq();
        }
        t1 = t2.mul(t1);
        let mut t2 = t1.sq();
        for _ in 1..10 {
            t2 = t2.sq();
        }
        t2 = t2.mul(t1);
        let mut t3 = t2.sq();
        for _ in 1..20 {
            t3 = t3.sq();
        }
        t2 = t3.mul(t2);
        let mut t2 = t2.sq();
        for _ in 1..10 {
            t2 = t2.sq();
        }
        t1 = t2.mul(t1);
        let mut t2 = t1.sq();
        for _ in 1..50 {
            t2 = t2.sq();
        }
        t2 = t2.mul(t1);
        let mut t3 = t2.sq();
        for _ in 1..100 {
            t3 = t3.sq();
        }
        t2 = t3.mul(t2);
        let mut t2 = t2.sq();
        for _ in 1..50 {
            t2 = t2.sq();
        }
        t1 = t2.mul(t1);
        let mut t1 = t1.sq();
        for _ in 1..5 {
            t1 = t1.sq();
        }
        t1.mul(t0)
    }

    fn is_zero(self) -> bool {
        self.to_bytes() == [0u8; 32]
    }

    fn is_negative(self) -> bool {
        (self.to_bytes()[0] & 1) == 1
    }

    fn eq_ct(self, other: Self) -> bool {
        constant_time_eq(&self.to_bytes(), &other.to_bytes())
    }

    fn conditional_select(a: Self, b: Self, choice: u8) -> Self {
        let mask = 0u64.wrapping_sub((choice & 1) as u64);
        Self([
            a.0[0] ^ (mask & (a.0[0] ^ b.0[0])),
            a.0[1] ^ (mask & (a.0[1] ^ b.0[1])),
            a.0[2] ^ (mask & (a.0[2] ^ b.0[2])),
            a.0[3] ^ (mask & (a.0[3] ^ b.0[3])),
            a.0[4] ^ (mask & (a.0[4] ^ b.0[4])),
        ])
    }
}

/// Extended twisted Edwards point `(X, Y, Z, T)` on Ed25519 (`-x^2 + y^2 = 1 + d*x^2*y^2`).
#[derive(Clone, Copy, Debug)]
struct ExtPoint {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

impl ExtPoint {
    const IDENTITY: Self = Self {
        x: Fe::ZERO,
        y: Fe::ONE,
        z: Fe::ONE,
        t: Fe::ZERO,
    };

    /// RFC 8032 §5.1 Ed25519 basepoint B (compressed `58666666...66`).
    fn basepoint() -> Self {
        let mut b_bytes = [0x66u8; 32];
        b_bytes[0] = 0x58;
        Self::decompress(&b_bytes).expect("Ed25519 basepoint must decompress")
    }

    fn decompress(bytes: &[u8; 32]) -> Result<Self, String> {
        let sign_bit = (bytes[31] >> 7) & 1;
        let mut y_bytes = *bytes;
        y_bytes[31] &= 0x7f;

        let y = Fe::from_bytes(&y_bytes);
        if !constant_time_eq(&y.to_bytes(), &y_bytes) {
            return Err("invalid Ed25519 point: non-canonical y coordinate".to_string());
        }

        let y2 = y.sq();
        let u = y2.sub(Fe::ONE);
        let v = Fe::EDWARDS_D.mul(y2).add(Fe::ONE);

        // Candidate x = u * v^3 * (u * v^7)^((p - 5) / 8)
        let v3 = v.sq().mul(v);
        let v7 = v3.sq().mul(v);
        let uv3 = u.mul(v3);
        let uv7 = u.mul(v7);
        let mut x = uv3.mul(uv7.pow22523());

        let vx2 = v.mul(x.sq());
        if vx2.eq_ct(u) {
            // x is valid
        } else if vx2.eq_ct(u.neg()) {
            x = x.mul(Fe::SQRT_M1);
        } else {
            return Err("invalid Ed25519 point: coordinate not on curve".to_string());
        }

        if x.is_zero() && sign_bit == 1 {
            return Err("invalid Ed25519 point: negative zero x".to_string());
        }
        if (x.is_negative() as u8) != sign_bit {
            x = x.neg();
        }

        Ok(Self {
            x,
            y,
            z: Fe::ONE,
            t: x.mul(y),
        })
    }

    fn compress(self) -> [u8; 32] {
        let z_inv = self.z.invert();
        let x = self.x.mul(z_inv);
        let y = self.y.mul(z_inv);
        let mut out = y.to_bytes();
        if x.is_negative() {
            out[31] |= 0x80;
        }
        out
    }

    fn neg(self) -> Self {
        Self {
            x: self.x.neg(),
            y: self.y,
            z: self.z,
            t: self.t.neg(),
        }
    }

    fn add(self, rhs: Self) -> Self {
        let a = self.y.sub(self.x).mul(rhs.y.sub(rhs.x));
        let b = self.y.add(self.x).mul(rhs.y.add(rhs.x));
        let c = self.t.mul(Fe::EDWARDS_2D).mul(rhs.t);
        let d = self.z.mul(rhs.z);
        let d = d.add(d);
        let e = b.sub(a);
        let f = d.sub(c);
        let g = d.add(c);
        let h = b.add(a);
        Self {
            x: e.mul(f),
            y: g.mul(h),
            z: f.mul(g),
            t: e.mul(h),
        }
    }

    fn double(self) -> Self {
        let a = self.x.sq();
        let b = self.y.sq();
        let c = self.z.sq();
        let c = c.add(c);
        let d = a.neg();
        let e = self.x.add(self.y).sq().sub(a).sub(b);
        let g = d.add(b);
        let f = g.sub(c);
        let h = d.sub(b);
        Self {
            x: e.mul(f),
            y: g.mul(h),
            z: f.mul(g),
            t: e.mul(h),
        }
    }

    fn conditional_select(a: Self, b: Self, choice: u8) -> Self {
        Self {
            x: Fe::conditional_select(a.x, b.x, choice),
            y: Fe::conditional_select(a.y, b.y, choice),
            z: Fe::conditional_select(a.z, b.z, choice),
            t: Fe::conditional_select(a.t, b.t, choice),
        }
    }

    fn scalar_mul(self, scalar_le: &[u8; 32]) -> Self {
        let mut acc = Self::IDENTITY;
        let mut addend = self;
        for byte in scalar_le {
            for bit in 0..8 {
                let take = (*byte >> bit) & 1;
                let sum = acc.add(addend);
                acc = Self::conditional_select(acc, sum, take);
                addend = addend.double();
            }
        }
        acc
    }
}

/// Group order L = 2^252 + 27742317777372353535851937790883648493 (little-endian 64-bit limbs).
const ED25519_L_WORDS: [u64; 4] = [
    0x5812_631a_5cf5_d3ed,
    0x14de_f9de_a2f7_9cd6,
    0x0000_0000_0000_0000,
    0x1000_0000_0000_0000,
];

fn words_ge(a: &[u64; 4], b: &[u64; 4]) -> bool {
    for i in (0..4).rev() {
        if a[i] > b[i] {
            return true;
        }
        if a[i] < b[i] {
            return false;
        }
    }
    true
}

fn words_sub(a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
    let mut out = [0u64; 4];
    let mut borrow = 0u128;
    for i in 0..4 {
        let lhs = a[i] as u128;
        let rhs = (b[i] as u128) + borrow;
        if lhs >= rhs {
            out[i] = (lhs - rhs) as u64;
            borrow = 0;
        } else {
            out[i] = ((1u128 << 64) + lhs - rhs) as u64;
            borrow = 1;
        }
    }
    out
}

fn is_canonical_scalar(s: &[u8; 32]) -> bool {
    let words = [
        u64::from_le_bytes(s[0..8].try_into().unwrap()),
        u64::from_le_bytes(s[8..16].try_into().unwrap()),
        u64::from_le_bytes(s[16..24].try_into().unwrap()),
        u64::from_le_bytes(s[24..32].try_into().unwrap()),
    ];
    !words_ge(&words, &ED25519_L_WORDS)
}

fn scalar_reduce_512(hash: &[u8; 64]) -> [u8; 32] {
    let mut acc = [0u64; 4];
    for byte in hash.iter().rev() {
        for bit in (0..8).rev() {
            let b = ((*byte >> bit) & 1) as u64;
            let c0 = acc[0] >> 63;
            let c1 = acc[1] >> 63;
            let c2 = acc[2] >> 63;
            acc[0] = (acc[0] << 1) | b;
            acc[1] = (acc[1] << 1) | c0;
            acc[2] = (acc[2] << 1) | c1;
            acc[3] = (acc[3] << 1) | c2;
            if words_ge(&acc, &ED25519_L_WORDS) {
                acc = words_sub(acc, ED25519_L_WORDS);
            }
        }
    }
    let mut out = [0u8; 32];
    out[0..8].copy_from_slice(&acc[0].to_le_bytes());
    out[8..16].copy_from_slice(&acc[1].to_le_bytes());
    out[16..24].copy_from_slice(&acc[2].to_le_bytes());
    out[24..32].copy_from_slice(&acc[3].to_le_bytes());
    out
}

/// Verify an RFC 8032 Ed25519 signature over `message` using a 32-byte compressed `public_key`.
pub fn ed25519_verify(
    public_key: &[u8; 32],
    message: &[u8],
    signature: &[u8; 64],
) -> Result<(), String> {
    let a_point = ExtPoint::decompress(public_key)
        .map_err(|e| format!("Ed25519 public key error: {e}"))?;

    let mut r_bytes = [0u8; 32];
    let mut s_bytes = [0u8; 32];
    r_bytes.copy_from_slice(&signature[..32]);
    s_bytes.copy_from_slice(&signature[32..]);

    if !is_canonical_scalar(&s_bytes) {
        return Err("invalid Ed25519 signature: non-canonical scalar S".to_string());
    }
    let _r_point = ExtPoint::decompress(&r_bytes)
        .map_err(|e| format!("invalid Ed25519 signature R point: {e}"))?;

    let mut h = Sha512::new();
    h.update(r_bytes);
    h.update(public_key);
    h.update(message);
    let h_bytes: [u8; 64] = h.finalize().into();
    let k = scalar_reduce_512(&h_bytes);

    let sb = ExtPoint::basepoint().scalar_mul(&s_bytes);
    let neg_ka = a_point.neg().scalar_mul(&k);
    let check_r = sb.add(neg_ka).compress();

    if !constant_time_eq(&check_r, &r_bytes) {
        return Err(
            "invalid Ed25519 signature (tampered payload, bad signature, or wrong verifying key)"
                .to_string(),
        );
    }
    Ok(())
}

/// Constant-time byte slice comparison to prevent signature timing side channels.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Lowercase hexadecimal encoder.
pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Hexadecimal decoder (case-insensitive).
pub fn hex_decode(hex: &str) -> Result<Vec<u8>, String> {
    if !hex.len().is_multiple_of(2) {
        return Err("odd hex string length".to_string());
    }
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(c: u8) -> Result<u8, String> {
    match c {
        b'0'..=b'9' => Ok(c - b'0'),
        b'a'..=b'f' => Ok(c - b'a' + 10),
        b'A'..=b'F' => Ok(c - b'A' + 10),
        _ => Err(format!("invalid hex character '{}'", c as char)),
    }
}

/// Pure-Rust RFC 4648 URL-safe Base64 encoder (no `=` padding).
pub fn b64url_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    let (chunks, rem) = input.as_chunks::<3>();
    for chunk in chunks {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(TABLE[(n & 0x3f) as usize] as char);
    }
    match rem.len() {
        1 => {
            let n = (rem[0] as u32) << 16;
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        }
        2 => {
            let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
            out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        }
        _ => {}
    }
    out
}

/// Pure-Rust RFC 4648 URL-safe Base64 decoder (no padding required).
pub fn b64url_decode(input: &str) -> Result<Vec<u8>, String> {
    let stripped = input.trim_end_matches('=');
    let bytes = stripped.as_bytes();
    if bytes.len() % 4 == 1 {
        return Err("invalid base64url length".to_string());
    }
    let mut out = Vec::with_capacity((bytes.len() * 3) / 4);
    let (chunks, rem) = bytes.as_chunks::<4>();
    for chunk in chunks {
        let a = b64url_val(chunk[0])?;
        let b = b64url_val(chunk[1])?;
        let c = b64url_val(chunk[2])?;
        let d = b64url_val(chunk[3])?;
        out.push((a << 2) | (b >> 4));
        out.push((b << 4) | (c >> 2));
        out.push((c << 6) | d);
    }
    match rem.len() {
        2 => {
            let a = b64url_val(rem[0])?;
            let b = b64url_val(rem[1])?;
            out.push((a << 2) | (b >> 4));
        }
        3 => {
            let a = b64url_val(rem[0])?;
            let b = b64url_val(rem[1])?;
            let c = b64url_val(rem[2])?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        }
        _ => {}
    }
    Ok(out)
}

fn b64url_val(c: u8) -> Result<u8, String> {
    match c {
        b'A'..=b'Z' => Ok(c - b'A'),
        b'a'..=b'z' => Ok(c - b'a' + 26),
        b'0'..=b'9' => Ok(c - b'0' + 52),
        b'-' => Ok(62),
        b'_' => Ok(63),
        _ => Err(format!("invalid base64url character '{}'", c as char)),
    }
}

fn scalar_add_mul_mod_l(a: &[u8; 32], b: &[u8; 32], c: &[u8; 32]) -> [u8; 32] {
    // Compute (a * b + c) mod L using schoolbook 512-bit product + 512-bit reduction.
    let mut prod = [0u64; 8];
    let aw = [
        u64::from_le_bytes(a[0..8].try_into().unwrap()) as u128,
        u64::from_le_bytes(a[8..16].try_into().unwrap()) as u128,
        u64::from_le_bytes(a[16..24].try_into().unwrap()) as u128,
        u64::from_le_bytes(a[24..32].try_into().unwrap()) as u128,
    ];
    let bw = [
        u64::from_le_bytes(b[0..8].try_into().unwrap()) as u128,
        u64::from_le_bytes(b[8..16].try_into().unwrap()) as u128,
        u64::from_le_bytes(b[16..24].try_into().unwrap()) as u128,
        u64::from_le_bytes(b[24..32].try_into().unwrap()) as u128,
    ];
    for (i, &ai) in aw.iter().enumerate() {
        let mut carry = 0u128;
        for (j, &bj) in bw.iter().enumerate() {
            let cur = (prod[i + j] as u128) + ai * bj + carry;
            prod[i + j] = cur as u64;
            carry = cur >> 64;
        }
        prod[i + 4] = prod[i + 4].wrapping_add(carry as u64);
    }
    let cw = [
        u64::from_le_bytes(c[0..8].try_into().unwrap()) as u128,
        u64::from_le_bytes(c[8..16].try_into().unwrap()) as u128,
        u64::from_le_bytes(c[16..24].try_into().unwrap()) as u128,
        u64::from_le_bytes(c[24..32].try_into().unwrap()) as u128,
    ];
    let mut carry = 0u128;
    for i in 0..4 {
        let cur = (prod[i] as u128) + cw[i] + carry;
        prod[i] = cur as u64;
        carry = cur >> 64;
    }
    for limb in prod.iter_mut().skip(4) {
        let cur = (*limb as u128) + carry;
        *limb = cur as u64;
        carry = cur >> 64;
    }
    let mut buf = [0u8; 64];
    for (i, &w) in prod.iter().enumerate() {
        buf[i * 8..(i + 1) * 8].copy_from_slice(&w.to_le_bytes());
    }
    scalar_reduce_512(&buf)
}



/// Derive the 32-byte Ed25519 public key for a 32-byte secret seed (RFC 8032 section 5.1.5).
pub fn ed25519_public_key(seed: &[u8; 32]) -> [u8; 32] {
    ed25519_expand(seed).2
}

/// Expand a seed into `(clamped scalar, nonce prefix, public key)`.
fn ed25519_expand(seed: &[u8; 32]) -> ([u8; 32], [u8; 32], [u8; 32]) {
    let h: [u8; 64] = Sha512::digest(seed).into();
    let mut s = [0u8; 32];
    s.copy_from_slice(&h[..32]);
    s[0] &= 248;
    s[31] &= 127;
    s[31] |= 64;
    let mut prefix = [0u8; 32];
    prefix.copy_from_slice(&h[32..]);
    let pk = ExtPoint::basepoint().scalar_mul(&s).compress();
    (s, prefix, pk)
}

/// Deterministic RFC 8032 Ed25519 signature of `msg` with the key derived from `seed`.
pub fn ed25519_sign(seed: &[u8; 32], msg: &[u8]) -> [u8; 64] {
    let (s, prefix, pk) = ed25519_expand(seed);
    let mut r_hash = Sha512::new();
    r_hash.update(prefix);
    r_hash.update(msg);
    let r_digest: [u8; 64] = r_hash.finalize().into();
    let r = scalar_reduce_512(&r_digest);
    let r_point = ExtPoint::basepoint().scalar_mul(&r).compress();

    let mut k_hash = Sha512::new();
    k_hash.update(r_point);
    k_hash.update(pk);
    k_hash.update(msg);
    let k_digest: [u8; 64] = k_hash.finalize().into();
    let k = scalar_reduce_512(&k_digest);

    let sig_s = scalar_add_mul_mod_l(&k, &s, &r);
    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&r_point);
    sig[32..].copy_from_slice(&sig_s);
    sig
}


#[cfg(test)]
mod tests {
    use super::*;

    fn h32(s: &str) -> [u8; 32] {
        hex_decode(s).unwrap().try_into().unwrap()
    }

    #[test]
    fn rfc8032_vector_1_sign_and_verify() {
        let sk = h32("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60");
        let pk = h32("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
        assert_eq!(ed25519_public_key(&sk), pk);
        let sig = ed25519_sign(&sk, b"");
        assert_eq!(
            hex_encode(&sig),
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
        );
        ed25519_verify(&pk, b"", &sig).expect("verifies");
        assert!(ed25519_verify(&pk, b"x", &sig).is_err());
    }

    #[test]
    fn codecs_round_trip() {
        let bytes: Vec<u8> = (0u8..=255).collect();
        assert_eq!(b64url_decode(&b64url_encode(&bytes)).unwrap(), bytes);
        assert_eq!(hex_decode(&hex_encode(&bytes)).unwrap(), bytes);
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
    }
}
