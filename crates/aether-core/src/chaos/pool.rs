//! Generational handles and fixed-capacity pools with fallible allocation.

use serde::{Deserialize, Serialize};

/// Stable identifier: slot index plus a generation that is bumped on free, so stale handles
/// are rejected instead of aliasing a recycled slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Handle {
    pub index: u32,
    pub generation: u32,
}

impl Handle {
    pub const INVALID: Handle = Handle {
        index: u32::MAX,
        generation: 0,
    };

    pub fn is_valid(self) -> bool {
        self.index != u32::MAX
    }

    /// Pack into one `u64` (generation in the high half) for tool / scripting surfaces.
    pub fn to_u64(self) -> u64 {
        (u64::from(self.generation) << 32) | u64::from(self.index)
    }

    pub fn from_u64(v: u64) -> Self {
        Self {
            index: (v & 0xFFFF_FFFF) as u32,
            generation: (v >> 32) as u32,
        }
    }
}

/// Allocation failure from a [`Pool`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolFull {
    pub capacity: usize,
}

impl std::fmt::Display for PoolFull {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "pool full (capacity {})", self.capacity)
    }
}

impl std::error::Error for PoolFull {}

#[derive(Clone, Debug)]
struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

/// Fixed-capacity generational pool. All storage is reserved up front; `alloc`/`free` never
/// reallocate. Iteration order is slot order, which is deterministic.
#[derive(Clone, Debug)]
pub struct Pool<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
    capacity: usize,
    live: usize,
}

impl<T> Pool<T> {
    pub fn with_capacity(capacity: usize) -> Self {
        let capacity = capacity.min(u32::MAX as usize - 1);
        let mut slots = Vec::with_capacity(capacity);
        for _ in 0..capacity {
            slots.push(Slot {
                generation: 1,
                value: None,
            });
        }
        // Free list is popped from the back; fill so slot 0 is allocated first.
        let free: Vec<u32> = (0..capacity as u32).rev().collect();
        Self {
            slots,
            free,
            capacity,
            live: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn len(&self) -> usize {
        self.live
    }

    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// The handle the next successful [`alloc`](Self::alloc) will return.
    pub fn next_handle(&self) -> Result<Handle, PoolFull> {
        let index = *self.free.last().ok_or(PoolFull {
            capacity: self.capacity,
        })?;
        Ok(Handle {
            index,
            generation: self.slots[index as usize].generation,
        })
    }

    pub fn alloc(&mut self, value: T) -> Result<Handle, PoolFull> {
        let Some(index) = self.free.pop() else {
            return Err(PoolFull {
                capacity: self.capacity,
            });
        };
        let slot = &mut self.slots[index as usize];
        slot.value = Some(value);
        self.live += 1;
        Ok(Handle {
            index,
            generation: slot.generation,
        })
    }

    pub fn free(&mut self, h: Handle) -> Option<T> {
        let slot = self.slots.get_mut(h.index as usize)?;
        if slot.generation != h.generation || slot.value.is_none() {
            return None;
        }
        let v = slot.value.take();
        slot.generation = slot.generation.wrapping_add(1).max(1);
        self.free.push(h.index);
        self.live -= 1;
        v
    }

    pub fn get(&self, h: Handle) -> Option<&T> {
        let slot = self.slots.get(h.index as usize)?;
        if slot.generation != h.generation {
            return None;
        }
        slot.value.as_ref()
    }

    pub fn get_mut(&mut self, h: Handle) -> Option<&mut T> {
        let slot = self.slots.get_mut(h.index as usize)?;
        if slot.generation != h.generation {
            return None;
        }
        slot.value.as_mut()
    }

    /// Handle for a live slot index (used by dense iteration).
    pub fn handle_at(&self, index: usize) -> Option<Handle> {
        let slot = self.slots.get(index)?;
        slot.value.as_ref()?;
        Some(Handle {
            index: index as u32,
            generation: slot.generation,
        })
    }

    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    pub fn at(&self, index: usize) -> Option<&T> {
        self.slots.get(index)?.value.as_ref()
    }

    pub fn at_mut(&mut self, index: usize) -> Option<&mut T> {
        self.slots.get_mut(index)?.value.as_mut()
    }

    pub fn iter(&self) -> impl Iterator<Item = (Handle, &T)> {
        self.slots.iter().enumerate().filter_map(|(i, s)| {
            s.value.as_ref().map(|v| {
                (
                    Handle {
                        index: i as u32,
                        generation: s.generation,
                    },
                    v,
                )
            })
        })
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Handle, &mut T)> {
        self.slots.iter_mut().enumerate().filter_map(|(i, s)| {
            let g = s.generation;
            s.value.as_mut().map(|v| {
                (
                    Handle {
                        index: i as u32,
                        generation: g,
                    },
                    v,
                )
            })
        })
    }
}

/// FNV-1a 64-bit hasher over raw bit patterns; used for the deterministic state hash.
#[derive(Clone, Copy, Debug)]
pub struct StateHasher(u64);

impl Default for StateHasher {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl StateHasher {
    #[inline]
    pub fn u8(&mut self, v: u8) {
        self.0 ^= u64::from(v);
        self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
    }

    #[inline]
    pub fn u32(&mut self, v: u32) {
        for b in v.to_le_bytes() {
            self.u8(b);
        }
    }

    #[inline]
    pub fn u64(&mut self, v: u64) {
        for b in v.to_le_bytes() {
            self.u8(b);
        }
    }

    #[inline]
    pub fn f32(&mut self, v: f32) {
        // Normalise -0.0 so equal states hash equal.
        let v = if v == 0.0 { 0.0 } else { v };
        self.u32(v.to_bits());
    }

    #[inline]
    pub fn vec3(&mut self, v: glam::Vec3) {
        self.f32(v.x);
        self.f32(v.y);
        self.f32(v.z);
    }

    #[inline]
    pub fn quat(&mut self, q: glam::Quat) {
        self.f32(q.x);
        self.f32(q.y);
        self.f32(q.z);
        self.f32(q.w);
    }

    pub fn finish(&self) -> u64 {
        self.0
    }
}

/// Small deterministic PRNG (SplitMix64); no dependency on platform RNGs.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`.
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / (1u64 << 24) as f32
    }

    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }

    /// Approximately normal (sum of uniforms), mean 0, unit-ish variance.
    pub fn gauss(&mut self) -> f32 {
        let mut s = 0.0;
        for _ in 0..4 {
            s += self.next_f32();
        }
        (s - 2.0) * 1.732
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_alloc_free_generation() {
        let mut p: Pool<u32> = Pool::with_capacity(2);
        let a = p.alloc(1).unwrap();
        let b = p.alloc(2).unwrap();
        assert!(p.alloc(3).is_err());
        assert_eq!(p.free(a), Some(1));
        assert!(p.get(a).is_none(), "stale handle must be rejected");
        let c = p.alloc(4).unwrap();
        assert_eq!(c.index, a.index);
        assert_ne!(c.generation, a.generation);
        assert_eq!(p.get(b), Some(&2));
        assert_eq!(Handle::from_u64(c.to_u64()), c);
    }

    #[test]
    fn rng_is_deterministic() {
        let mut a = Rng::new(7);
        let mut b = Rng::new(7);
        for _ in 0..16 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
    }
}
