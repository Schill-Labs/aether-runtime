//! ClusterLatch — agent-native dense mesh cluster bind+hash (NOT Nanite).
//!
//! Latches LOD/cluster recipes for agent density without virtualized geo claims.

use crate::hash::{fnv_digest, world_hash};
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct ClusterLatch {
    pub clusters: Vec<(String, u32)>, // id, triangle_est
    pub last_hash: Option<String>,
}

impl ClusterLatch {
    pub fn clear(&mut self) {
        self.clusters.clear();
        self.last_hash = None;
    }

    pub fn latch(
        &mut self,
        world: &World,
        materials: &BTreeMap<i32, String>,
        id: &str,
        triangles: u32,
    ) -> Result<Value, String> {
        if id.trim().is_empty() {
            return Err("id required".into());
        }
        self.clusters.push((id.into(), triangles));
        let digest = self
            .clusters
            .iter()
            .map(|(i, t)| format!("{i}:{t}"))
            .collect::<Vec<_>>()
            .join("|");
        let cluster_hash = fnv_digest(&format!("cluster|{digest}"));
        self.last_hash.replace(cluster_hash.clone());
        let (wh, entity_count) = world_hash(world, materials);
        Ok(json!({
            "ok": true,
            "id": id,
            "triangles": triangles,
            "clusters": self.clusters.len(),
            "cluster_hash": cluster_hash,
            "world_hash": wh,
            "entity_count": entity_count,
            "technique": "cluster_latch",
            "not": "nanite",
            "one_shot": true,
        }))
    }
}



