//! Deterministic math primitives, entity identifiers, seeded PRNG, and FNV-1a trace hashing.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

/// Canonical 64-bit entity identifier for NPCs, targets, and obstacles.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct EntityId(pub u64);

impl fmt::Display for EntityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "entity#{}", self.0)
    }
}

impl From<u64> for EntityId {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl From<EntityId> for u64 {
    fn from(value: EntityId) -> Self {
        value.0
    }
}

/// Lightweight deterministic 3D vector serialized as `[x, y, z]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Vec3(pub [f32; 3]);

impl Vec3 {
    /// Zero vector `(0, 0, 0)`.
    pub const ZERO: Self = Self([0.0, 0.0, 0.0]);
    /// Unit +X axis `(1, 0, 0)`.
    pub const X: Self = Self([1.0, 0.0, 0.0]);
    /// Unit +Y axis `(0, 1, 0)`.
    pub const Y: Self = Self([0.0, 1.0, 0.0]);
    /// Unit +Z axis `(0, 0, 1)`.
    pub const Z: Self = Self([0.0, 0.0, 1.0]);

    /// Construct a 3D vector from components.
    #[inline]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self([x, y, z])
    }

    /// X component.
    #[inline]
    pub const fn x(self) -> f32 {
        self.0[0]
    }

    /// Y component.
    #[inline]
    pub const fn y(self) -> f32 {
        self.0[1]
    }

    /// Z component.
    #[inline]
    pub const fn z(self) -> f32 {
        self.0[2]
    }

    /// Convert to raw `[f32; 3]` array.
    #[inline]
    pub const fn to_array(self) -> [f32; 3] {
        self.0
    }

    /// True if all three components are finite (neither NaN nor infinite).
    #[inline]
    pub fn is_finite(self) -> bool {
        self.0[0].is_finite() && self.0[1].is_finite() && self.0[2].is_finite()
    }

    /// Dot product `self · other`.
    #[inline]
    pub fn dot(self, other: Self) -> f32 {
        self.0[0] * other.0[0] + self.0[1] * other.0[1] + self.0[2] * other.0[2]
    }

    /// Squared Euclidean length.
    #[inline]
    pub fn length_squared(self) -> f32 {
        self.dot(self)
    }

    /// Euclidean length.
    #[inline]
    pub fn length(self) -> f32 {
        self.length_squared().sqrt()
    }

    /// Squared Euclidean distance to `other`.
    #[inline]
    pub fn distance_squared(self, other: Self) -> f32 {
        (self - other).length_squared()
    }

    /// Euclidean distance to `other`.
    #[inline]
    pub fn distance(self, other: Self) -> f32 {
        (self - other).length()
    }

    /// Unit-length direction vector, or [`Self::ZERO`] if length is near zero.
    #[inline]
    pub fn normalize_or_zero(self) -> Self {
        let len_sq = self.length_squared();
        if len_sq > 1e-12 && len_sq.is_finite() {
            let inv = len_sq.sqrt().recip();
            Self([self.0[0] * inv, self.0[1] * inv, self.0[2] * inv])
        } else {
            Self::ZERO
        }
    }

    /// Linearly interpolate between `self` and `other` by `t`.
    #[inline]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self([
            self.0[0] + (other.0[0] - self.0[0]) * t,
            self.0[1] + (other.0[1] - self.0[1]) * t,
            self.0[2] + (other.0[2] - self.0[2]) * t,
        ])
    }
}

impl From<[f32; 3]> for Vec3 {
    #[inline]
    fn from(v: [f32; 3]) -> Self {
        Self(v)
    }
}

impl From<Vec3> for [f32; 3] {
    #[inline]
    fn from(v: Vec3) -> Self {
        v.0
    }
}

impl Add for Vec3 {
    type Output = Self;
    #[inline]
    fn add(self, rhs: Self) -> Self::Output {
        Self([
            self.0[0] + rhs.0[0],
            self.0[1] + rhs.0[1],
            self.0[2] + rhs.0[2],
        ])
    }
}

impl AddAssign for Vec3 {
    #[inline]
    fn add_assign(&mut self, rhs: Self) {
        self.0[0] += rhs.0[0];
        self.0[1] += rhs.0[1];
        self.0[2] += rhs.0[2];
    }
}

impl Sub for Vec3 {
    type Output = Self;
    #[inline]
    fn sub(self, rhs: Self) -> Self::Output {
        Self([
            self.0[0] - rhs.0[0],
            self.0[1] - rhs.0[1],
            self.0[2] - rhs.0[2],
        ])
    }
}

impl SubAssign for Vec3 {
    #[inline]
    fn sub_assign(&mut self, rhs: Self) {
        self.0[0] -= rhs.0[0];
        self.0[1] -= rhs.0[1];
        self.0[2] -= rhs.0[2];
    }
}

impl Mul<f32> for Vec3 {
    type Output = Self;
    #[inline]
    fn mul(self, rhs: f32) -> Self::Output {
        Self([self.0[0] * rhs, self.0[1] * rhs, self.0[2] * rhs])
    }
}

impl Div<f32> for Vec3 {
    type Output = Self;
    #[inline]
    fn div(self, rhs: f32) -> Self::Output {
        Self([self.0[0] / rhs, self.0[1] / rhs, self.0[2] / rhs])
    }
}

impl Neg for Vec3 {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self::Output {
        Self([-self.0[0], -self.0[1], -self.0[2]])
    }
}

impl fmt::Display for Vec3 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({:.2}, {:.2}, {:.2})", self.0[0], self.0[1], self.0[2])
    }
}

/// Deterministic seeded PRNG (SplitMix64) for reproducible weighted random selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    /// Create a generator from an explicit 64-bit seed.
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Current internal state (for save/replay snapshots).
    pub const fn state(self) -> u64 {
        self.state
    }

    /// Next uniformly distributed 64-bit unsigned integer.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Next uniformly distributed `f32` in `[0.0, 1.0)` using the top 24 exact mantissa bits.
    pub fn next_f32(&mut self) -> f32 {
        let bits = (self.next_u64() >> 40) as u32;
        (bits as f32) / ((1u32 << 24) as f32)
    }
}

/// Deterministic 64-bit FNV-1a hasher for execution trace verification.
#[derive(Clone, Copy, Debug)]
pub struct TraceHasher {
    hash: u64,
}

impl Default for TraceHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl TraceHasher {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    /// Start a new FNV-1a 64-bit hash.
    pub const fn new() -> Self {
        Self {
            hash: Self::OFFSET_BASIS,
        }
    }

    /// Feed raw bytes into the hash.
    #[inline]
    pub fn feed_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.hash ^= u64::from(b);
            self.hash = self.hash.wrapping_mul(Self::PRIME);
        }
    }

    /// Feed a length-delimited string so concatenation is unambiguous.
    #[inline]
    pub fn feed_str(&mut self, s: &str) {
        self.feed_u64(s.len() as u64);
        self.feed_bytes(s.as_bytes());
    }

    /// Feed a single byte tag.
    #[inline]
    pub fn feed_u8(&mut self, v: u8) {
        self.feed_bytes(&[v]);
    }

    /// Feed a little-endian `u64`.
    #[inline]
    pub fn feed_u64(&mut self, v: u64) {
        self.feed_bytes(&v.to_le_bytes());
    }

    /// Feed a quantized float (centi-units) so tiny cross-platform rounding differences do not drift.
    #[inline]
    pub fn feed_f32_centi(&mut self, v: f32) {
        let q = if v.is_finite() {
            (v * 100.0).round() as i64
        } else {
            i64::MIN
        };
        self.feed_bytes(&q.to_le_bytes());
    }

    /// Final 64-bit hash value.
    #[inline]
    pub const fn finish(self) -> u64 {
        self.hash
    }

    /// Final 16-character lowercase hexadecimal digest.
    pub fn finish_hex(self) -> String {
        format!("{:016x}", self.hash)
    }
}
