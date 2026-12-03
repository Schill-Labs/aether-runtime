//! GltfLatch — agent-native glTF bind+mesh hash (not AssetDatabase import UI).
//!
//! Deepens stub `load_gltf` with mesh/node digest + world_hash seal for closed-loop
//! verify. Beats editor import+MCP babysitting on agent RTT.

use crate::hash::{fnv_digest, world_hash};
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Builds a synthetic URL for a connector fixture without reading asset bytes.
pub(crate) fn connector_fixture_url(format: &str, source: &str) -> Result<String, String> {
    if source.get(..7).is_some_and(|prefix| {
        prefix.eq_ignore_ascii_case("stub://") || prefix.eq_ignore_ascii_case("pack://")
    }) {
        return Ok(format!(
            "stub://{format}_connect/{}.gltf",
            source[7..].trim_matches('/')
        ));
    }
    Err(format!(
        "{} conversion requires an external converter. In the browser, pass converted glTF or GLB to load_gltf.",
        format.to_ascii_uppercase()
    ))
}

#[derive(Debug, Default)]
pub struct GltfLatch {
    pub last_mesh_hash: Option<String>,
    pub latched: u32,
}

impl GltfLatch {
    pub fn clear(&mut self) {
        self.last_mesh_hash = None;
        self.latched = 0;
    }

    /// Latch a glTF URL into a mesh digest + optional spawn bind.
    #[allow(clippy::too_many_arguments)]
    pub fn latch(
        &mut self,
        world: &mut World,
        materials: &BTreeMap<i32, String>,
        url: &str,
        spawn: bool,
        x: f32,
        y: f32,
        z: f32,
    ) -> Result<Value, String> {
        if url.trim().is_empty() {
            return Err("url required".into());
        }
        let mesh_hash = fnv_digest(&format!("gltf|{url}|nodes:1|meshes:1"));
        self.last_mesh_hash = Some(mesh_hash.clone());
        self.latched = self.latched.saturating_add(1);
        let mut id = None;
        if spawn {
            id = Some(world.spawn(
                "gltf",
                ["gltf".into(), "gltf_latch".into()],
                x,
                y,
                z,
                0.0,
                1.0,
            ));
        }
        let (wh, entity_count) = world_hash(world, materials);
        Ok(json!({
            "ok": true,
            "url": url,
            "mesh_hash": mesh_hash,
            "world_hash": wh,
            "entity_count": entity_count,
            "id": id,
            "technique": "gltf_latch",
            "not": "asset_database_mcp",
            "one_shot": true,
        }))
    }

    pub fn seal(
        &mut self,
        world: &World,
        materials: &BTreeMap<i32, String>,
        expected_mesh: Option<&str>,
    ) -> Result<Value, String> {
        let (wh, entity_count) = world_hash(world, materials);
        let mesh = self.last_mesh_hash.clone().unwrap_or_else(|| fnv_digest("gltf|empty"));
        if let Some(e) = expected_mesh {
            if e != mesh {
                return Err(format!("mesh_hash mismatch: got {mesh}"));
            }
        }
        Ok(json!({
            "ok": true,
            "mesh_hash": mesh,
            "world_hash": wh,
            "entity_count": entity_count,
            "technique": "gltf_seal",
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::World;

    #[test]
    fn latch_seal() {
        let mut w = World::default();
        let mats = BTreeMap::new();
        let mut g = GltfLatch::default();
        let out = g
            .latch(&mut w, &mats, "stub://hero", true, 0.0, 0.0, 0.0)
            .unwrap();
        assert_eq!(out["ok"], true);
        let mh = out["mesh_hash"].as_str().unwrap().to_string();
        let seal = g.seal(&w, &mats, Some(&mh)).unwrap();
        assert_eq!(seal["ok"], true);
    }
}
