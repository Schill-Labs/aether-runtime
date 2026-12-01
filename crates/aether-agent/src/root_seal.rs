//! RootSeal — agent-native root-motion delta + hash (not AnimBP root motion graphs).
//!
//! Agents apply locomotion root deltas; seal folds into motion digest for world_hash.

use crate::hash::{fnv_digest, quant_centi, world_hash};
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct RootSeal {
    pub dx: f32,
    pub dz: f32,
    pub dyaw: f32,
    pub last: Option<String>,
}

impl RootSeal {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn apply(
        &mut self,
        world: &mut World,
        materials: &BTreeMap<i32, String>,
        id: i32,
        dx: f32,
        dz: f32,
        dyaw: f32,
    ) -> Result<Value, String> {
        let e = world
            .get_mut(id)
            .ok_or_else(|| format!("entity {id} missing"))?;
        e.x += dx;
        e.z += dz;
        e.yaw += dyaw;
        self.dx = dx;
        self.dz = dz;
        self.dyaw = dyaw;
        let digest = format!(
            "root|{}:{},{},{}",
            id,
            quant_centi(dx),
            quant_centi(dz),
            quant_centi(dyaw)
        );
        let root_hash = fnv_digest(&digest);
        self.last = Some(root_hash.clone());
        let (wh, entity_count) = world_hash(world, materials);
        Ok(json!({
            "ok": true,
            "id": id,
            "root_hash": root_hash,
            "world_hash": wh,
            "entity_count": entity_count,
            "technique": "root_seal",
            "not": "anim_blueprint_root_motion",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::World;

    #[test]
    fn root_apply() {
        let mut w = World::default();
        let id = w.spawn("orb", ["ai".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        let mats = BTreeMap::new();
        let mut r = RootSeal::default();
        let out = r.apply(&mut w, &mats, id, 1.0, 0.5, 0.1).unwrap();
        assert_eq!(out["ok"], true);
    }
}
