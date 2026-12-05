//! Deterministic, serializable, seedable PRNG for ability execution calculations.
//!
//! Uses Xoshiro256** initialized via SplitMix64 so identical seeds always produce
//! bit-exact identical sequences across all platforms without OS entropy or wall-clock input.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Deterministic PRNG passed explicitly into simulation ticks and execution calculations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AbilityRng {
    state: [u64; 4],
}

impl AbilityRng {
    /// Create a deterministic generator from a 64-bit seed via SplitMix64 expansion.
    pub fn from_seed(seed: u64) -> Self {
        let mut sm = seed;
        let mut next_sm = || {
            sm = sm.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = sm;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        let mut state = [next_sm(), next_sm(), next_sm(), next_sm()];
        if state == [0; 4] {
            state[0] = 0x9E37_79B9_7F4A_7C15;
        }
        Self { state }
    }

    /// Generate the next 64-bit unsigned integer (Xoshiro256**).
    pub fn next_u64(&mut self) -> u64 {
        let result = self.state[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = self.state[1] << 17;

        self.state[2] ^= self.state[0];
        self.state[3] ^= self.state[1];
        self.state[1] ^= self.state[2];
        self.state[0] ^= self.state[3];

        self.state[2] ^= t;
        self.state[3] = self.state[3].rotate_left(45);

        result
    }

    /// Generate a deterministic float uniformly distributed in `[0.0, 1.0)`.
    pub fn next_f64(&mut self) -> f64 {
        const SCALE: f64 = 1.0 / ((1u64 << 53) as f64);
        ((self.next_u64() >> 11) as f64) * SCALE
    }

    /// Generate a deterministic float in `[min, max)`. If `min >= max`, returns `min`.
    pub fn range_f64(&mut self, min: f64, max: f64) -> f64 {
        if !(min.is_finite() && max.is_finite()) || min >= max {
            return min;
        }
        min + (max - min) * self.next_f64()
    }

    /// Generate a deterministic integer in `[min, max]` inclusive. If `min >= max`, returns `min`.
    pub fn range_u64_inclusive(&mut self, min: u64, max: u64) -> u64 {
        if min >= max {
            return min;
        }
        let span = max - min;
        if span == u64::MAX {
            return self.next_u64();
        }
        let range = span + 1;
        // Rejection sampling eliminates modulo bias deterministically.
        let threshold = u64::MAX - (u64::MAX % range);
        loop {
            let v = self.next_u64();
            if v < threshold {
                return min + (v % range);
            }
        }
    }

    /// Return `true` with probability `probability` clamped to `[0.0, 1.0]`.
    pub fn chance(&mut self, probability: f64) -> bool {
        if !probability.is_finite() || probability <= 0.0 {
            return false;
        }
        if probability >= 1.0 {
            return true;
        }
        self.next_f64() < probability
    }

    /// Derive an independent deterministic child stream without mutating this stream.
    pub fn fork(&self, salt: u64) -> Self {
        let mixed = self.state[0]
            ^ self.state[1].rotate_left(13)
            ^ self.state[2].rotate_left(29)
            ^ self.state[3].rotate_left(47)
            ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        Self::from_seed(mixed)
    }

    /// Mix the complete RNG state into a SHA-256 hasher.
    pub fn write_hash(&self, hasher: &mut Sha256) {
        for word in self.state {
            hasher.update(word.to_le_bytes());
        }
    }
}
