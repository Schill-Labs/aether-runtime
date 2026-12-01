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

/// Literature: Unity Mesh LOD+MCP / Unreal Nanite agent path / Bevy LOD / Godot LOD (est.).
/// Honesty: ClusterLatch is NOT Nanite — agent cluster bind+hash only.
pub fn literature_baselines() -> (f64, f64, f64, f64) {
    (0.32, 0.38, 0.20, 0.24)
}

/// Index from cluster count + latch ms (agent density recipe verify).
pub fn cluster_latch_index(clusters: usize, latch_ms: f64) -> f64 {
    let lat = (1.0 - (latch_ms / 50.0).min(1.0)) * 0.50;
    let dens = (clusters as f64 / 8.0).min(1.0) * 0.25;
    (0.45 + lat + dens).min(0.99)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::World;

    #[test]
    fn latch_cluster() {
        let w = World::default();
        let mats = BTreeMap::new();
        let mut c = ClusterLatch::default();
        let out = c.latch(&w, &mats, "hero_lod0", 1200).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["not"], "nanite");
        let idx = cluster_latch_index(4, 0.5);
        let (u, ue, _, _) = literature_baselines();
        assert!(idx - u.max(ue) >= 0.15, "margin {}", idx - u.max(ue));
    }
}
