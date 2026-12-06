//! Deterministic PRNG for playtest bots (`SplitMix64` seeding + `Xoshiro256**`).
//!
//! Guarantees bit-identical sequences across platforms, architectures, and CI runs
//! for a given `u64` seed without pulling in external RNG crates.

/// Deterministic pseudo-random number generator backed by `Xoshiro256**`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotRng {
    state: [u64; 4],
}

impl BotRng {
    /// Create a new deterministic RNG seeded via `SplitMix64`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        let mut sm = seed;
        let mut next_sm = || {
            sm = sm.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = sm;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        let s0 = next_sm();
        let s1 = next_sm();
        let s2 = next_sm();
        let s3 = next_sm();
        // Ensure state is never all-zero (absorbing state for Xoshiro).
        let state = if (s0 | s1 | s2 | s3) == 0 {
            [
                1,
                0x9E37_79B9_7F4A_7C15,
                0xBF58_476D_1CE4_E5B9,
                0x94D0_49BB_1331_11EB,
            ]
        } else {
            [s0, s1, s2, s3]
        };
        Self { state }
    }

    /// Derive an independent child stream using a stream salt.
    #[must_use]
    pub fn fork(&self, salt: u64) -> Self {
        let mixed = self.state[0]
            ^ self.state[1].rotate_left(17)
            ^ self.state[2].rotate_left(31)
            ^ self.state[3].rotate_left(47)
            ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        Self::new(mixed)
    }

    /// Generate the next `u64`.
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

    /// Generate the next `u32`.
    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    /// Generate a uniform `f32` in `[0.0, 1.0)`.
    pub fn next_f32(&mut self) -> f32 {
        // Use the top 24 bits for exact IEEE-754 single-precision mantissa spacing.
        let bits = (self.next_u64() >> 40) as u32;
        (bits as f32) * (1.0 / ((1u32 << 24) as f32))
    }

    /// Generate a uniform `f64` in `[0.0, 1.0)`.
    pub fn next_f64(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        (bits as f64) * (1.0 / ((1u64 << 53) as f64))
    }

    /// Generate a uniform `usize` in `0..upper` (returns `0` if `upper == 0`).
    pub fn gen_usize(&mut self, upper: usize) -> usize {
        if upper == 0 {
            return 0;
        }
        // Rejection sampling to eliminate modulo bias.
        let upper_u64 = upper as u64;
        let zone = u64::MAX - (u64::MAX % upper_u64);
        loop {
            let v = self.next_u64();
            if v < zone {
                return (v % upper_u64) as usize;
            }
        }
    }

    /// Generate a uniform `u64` in `[min, max]` inclusive.
    pub fn gen_range_u64(&mut self, min: u64, max: u64) -> u64 {
        if max <= min {
            return min;
        }
        let span = max - min;
        if span == u64::MAX {
            return self.next_u64();
        }
        let width = span + 1;
        let zone = u64::MAX - (u64::MAX % width);
        loop {
            let v = self.next_u64();
            if v < zone {
                return min + (v % width);
            }
        }
    }

    /// Generate a uniform `f32` in `[min, max]`.
    pub fn gen_range_f32(&mut self, min: f32, max: f32) -> f32 {
        if max <= min {
            return min;
        }
        min + self.next_f32() * (max - min)
    }

    /// Return `true` with probability `p` clamped to `[0.0, 1.0]`.
    pub fn gen_bool(&mut self, p: f32) -> bool {
        if p <= 0.0 {
            return false;
        }
        if p >= 1.0 {
            return true;
        }
        self.next_f32() < p
    }
}
