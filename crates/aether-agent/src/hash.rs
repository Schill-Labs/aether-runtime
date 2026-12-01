//! FNV-1a world fingerprint — parity with `src/engine/world/WorldHash.ts`.

use crate::world::World;

/// Hash entities + scene extras + optional motion digest (clip graphs / anims).
/// Empty `motion` preserves pre-motion hash stability for worlds with no recipes.
pub fn world_hash(world: &World, motion: &str) -> (String, usize) {
    let mut h: u32 = 2166136261;
    let mut feed = |s: &str| {
        for b in s.bytes() {
            h ^= u32::from(b);
            h = h.wrapping_mul(16777619);
        }
    };
    feed(&world.scene);
    feed(&world.mood);
    feed(&world.instances.to_string());

    let mut ents: Vec<_> = world.values().collect();
    ents.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    feed(&ents.len().to_string());
    for e in &ents {
        feed(&e.name);
        let tags: String = e.tags.iter().cloned().collect::<Vec<_>>().join(",");
        feed(&tags);
        feed(&format!("{:.2}", e.x));
        feed(&format!("{:.2}", e.y));
        feed(&format!("{:.2}", e.z));
        feed(&format!("{:.2}", e.yaw));
        feed(&format!("{:.2}", e.scale));
    }
    if !motion.is_empty() {
        feed(motion);
    }
    (format!("{h:08x}"), ents.len())
}
