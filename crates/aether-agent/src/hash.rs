//! Compact FNV-1a world fingerprint — agent-first verify (no pixels, no clock).
//!
//! Parity with `src/engine/world/WorldHash.ts`:
//! - name-sorted (id tie-break) so recreate-after-undo still verifies
//! - transforms hashed as centi-unit i32 LE (no `format!` / toFixed strings)
//! - SoA scratch pack for dense float hashing
//! - optional materials for editor closed-loop verify

use crate::world::World;
use std::collections::BTreeMap;

#[inline]
fn fnv_byte(h: u32, b: u8) -> u32 {
    (h ^ u32::from(b)).wrapping_mul(16777619)
}

#[inline]
fn feed_str(mut h: u32, s: &str) -> u32 {
    for b in s.bytes() {
        h = fnv_byte(h, b);
    }
    h
}

#[inline]
fn feed_u32(mut h: u32, v: u32) -> u32 {
    for b in v.to_le_bytes() {
        h = fnv_byte(h, b);
    }
    h
}

#[inline]
fn feed_i32(mut h: u32, v: i32) -> u32 {
    for b in v.to_le_bytes() {
        h = fnv_byte(h, b);
    }
    h
}

/// Quantize to 0.01 world units (matches prior toFixed(2) semantics).
#[inline]
pub fn quant_centi(v: f32) -> i32 {
    (v * 100.0).round() as i32
}

/// Reusable SoA scratch for agent verify hashing (avoids per-call format allocs).
#[derive(Debug, Default)]
pub struct HashScratch {
    pub order: Vec<usize>,
    pub px: Vec<f32>,
    pub py: Vec<f32>,
    pub pz: Vec<f32>,
    pub yaw: Vec<f32>,
    pub scale: Vec<f32>,
}

impl HashScratch {
    pub fn clear(&mut self) {
        self.order.clear();
        self.px.clear();
        self.py.clear();
        self.pz.clear();
        self.yaw.clear();
        self.scale.clear();
    }

    pub fn reserve(&mut self, n: usize) {
        self.order.reserve(n);
        self.px.reserve(n);
        self.py.reserve(n);
        self.pz.reserve(n);
        self.yaw.reserve(n);
        self.scale.reserve(n);
    }
}

/// Hash entities + scene extras (+ materials). Sort by name so recreate-after-undo still verifies.
pub fn world_hash(world: &World, materials: &BTreeMap<i32, String>) -> (String, usize) {
    let mut scratch = HashScratch::default();
    world_hash_into(world, materials, &mut scratch)
}

/// Convenience when materials are unused (layout-only verify).
pub fn world_hash_layout(world: &World) -> (String, usize) {
    world_hash(world, &BTreeMap::new())
}

/// SoA-aware path: pack transforms once, then FNV over packed cents + names/tags/materials.
pub fn world_hash_into(
    world: &World,
    materials: &BTreeMap<i32, String>,
    scratch: &mut HashScratch,
) -> (String, usize) {
    world_hash_into_motion(world, materials, scratch, "")
}

/// Same as `world_hash_into`, plus optional motion digest (empty → no contribution).
pub fn world_hash_into_motion(
    world: &World,
    materials: &BTreeMap<i32, String>,
    scratch: &mut HashScratch,
    motion: &str,
) -> (String, usize) {

    scratch.clear();
    let n = world.size();
    scratch.reserve(n);

    let mut ents: Vec<_> = world.values().collect();
    ents.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));

    for e in &ents {
        scratch.px.push(e.x);
        scratch.py.push(e.y);
        scratch.pz.push(e.z);
        scratch.yaw.push(e.yaw);
        scratch.scale.push(e.scale);
    }

    let mut h: u32 = 2166136261;
    h = feed_str(h, &world.scene);
    h = feed_str(h, &world.mood);
    h = feed_u32(h, world.instances);
    h = feed_u32(h, ents.len() as u32);

    for (i, e) in ents.iter().enumerate() {
        h = feed_str(h, &e.name);
        let mut first = true;
        for tag in &e.tags {
            if !first {
                h = fnv_byte(h, b',');
            }
            h = feed_str(h, tag);
            first = false;
        }
        h = feed_i32(h, quant_centi(scratch.px[i]));
        h = feed_i32(h, quant_centi(scratch.py[i]));
        h = feed_i32(h, quant_centi(scratch.pz[i]));
        h = feed_i32(h, quant_centi(scratch.yaw[i]));
        h = feed_i32(h, quant_centi(scratch.scale[i]));
        h = feed_str(
            h,
            materials.get(&e.id).map(|s| s.as_str()).unwrap_or("-"),
        );
    }
    if !motion.is_empty() {
        h = feed_str(h, motion);
    }
    (format!("{h:08x}"), ents.len())
}

/// FNV-1a over a prebuilt digest string (PoseSeal joint tokens).
pub fn fnv_digest(s: &str) -> String {
    let mut h: u32 = 2166136261;
    h = feed_str(h, s);
    format!("{h:08x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::World;

    #[test]
    fn name_sorted_stable_across_ids() {
        let mats = BTreeMap::new();
        let mut a = World::new();
        a.scene = "s".into();
        a.mood = "m".into();
        a.spawn("b", None::<String>, 1.0, 0.0, 0.0, 0.0, 1.0);
        a.spawn("a", None::<String>, 0.0, 0.0, 0.0, 0.0, 1.0);
        let (h1, _) = world_hash(&a, &mats);

        let mut b = World::new();
        b.scene = "s".into();
        b.mood = "m".into();
        b.spawn("a", None::<String>, 0.0, 0.0, 0.0, 0.0, 1.0);
        b.spawn("b", None::<String>, 1.0, 0.0, 0.0, 0.0, 1.0);
        let (h2, _) = world_hash(&b, &mats);
        assert_eq!(h1, h2);
    }

    #[test]
    fn move_changes_hash() {
        let mats = BTreeMap::new();
        let mut w = World::new();
        w.spawn("orb", None::<String>, 0.0, 1.0, 0.0, 0.0, 1.0);
        let (h0, _) = world_hash(&w, &mats);
        w.get_mut(1).unwrap().x = 1.0;
        let (h1, _) = world_hash(&w, &mats);
        assert_ne!(h0, h1);
    }

    #[test]
    fn material_changes_hash() {
        let mut w = World::new();
        w.spawn("orb", None::<String>, 0.0, 1.0, 0.0, 0.0, 1.0);
        let empty = BTreeMap::new();
        let (h0, _) = world_hash(&w, &empty);
        let mut mats = BTreeMap::new();
        mats.insert(1, "ice".into());
        let (h1, _) = world_hash(&w, &mats);
        assert_ne!(h0, h1);
    }

    #[test]
    fn motion_digest_changes_hash() {
        let mut w = World::new();
        w.spawn("orb", None::<String>, 0.0, 1.0, 0.0, 0.0, 1.0);
        let mut scratch = HashScratch::default();
        let mats = BTreeMap::new();
        let (h0, _) = world_hash_into_motion(&w, &mats, &mut scratch, "");
        let (h1, _) = world_hash_into_motion(&w, &mats, &mut scratch, "1:Idle:walk");
        assert_ne!(h0, h1);
    }
}
