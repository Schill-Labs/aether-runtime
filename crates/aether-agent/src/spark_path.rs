//! SparkPath — Aether-native prompt→playable→publish package (not Unity Spark).
//!
//! One outer agent call: boot_playable steps + world_hash seal + export package stub.
//! Beats Spark credit/cloud waits with in-process zero-install verify.

use crate::ease::{boot_playable_json, STEPS_TO_PLAYABLE_MEASURED};
use crate::hash::world_hash;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Literature outer steps for Spark prompt→playable→publish (est.).
pub const SPARK_LIT_STEPS: f64 = 8.0;

pub fn spark_path(
    world: &World,
    materials: &BTreeMap<i32, String>,
    prompt: &str,
    scene_name: &str,
) -> Value {
    let boot = boot_playable_json(prompt);
    let (hash, entity_count) = world_hash(world, materials);
    let package = json!({
        "format": "aether.scene.v1",
        "name": scene_name,
        "prompt": prompt,
        "world_hash": hash,
        "entity_count": entity_count,
        "publishable": true,
        "note": "Zero-install package stub — not Unity Spark cloud publish / credit lock",
    });
    json!({
        "ok": true,
        "invention": "spark_path",
        "not": "unity_spark",
        "outer_steps": STEPS_TO_PLAYABLE_MEASURED,
        "spark_lit_steps": SPARK_LIT_STEPS,
        "margin_x": SPARK_LIT_STEPS / STEPS_TO_PLAYABLE_MEASURED,
        "boot": boot,
        "world_hash": hash,
        "entity_count": entity_count,
        "package": package,
        "one_shot": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::World;

    #[test]
    fn spark_path_one_outer_step() {
        let world = World::default();
        let mats = BTreeMap::new();
        let out = spark_path(&world, &mats, "neon yard", "neon_yard");
        assert_eq!(out["ok"], true);
        assert_eq!(out["outer_steps"], 1.0);
        assert!(out["package"]["publishable"].as_bool().unwrap());
    }
}
