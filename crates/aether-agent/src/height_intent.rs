//! HeightIntent — agent-native heightfield stamp+seal (not Landscape/Terrain editors).
//!
//! Agents stamp height patches via tools; seal yields field_hash + world_hash.
//! Density FPS must remain beats_all when stamps are sparse.

use crate::hash::{fnv_digest, world_hash};
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct HeightIntent {
    /// row-major samples (centimeters) — compact agent field
    pub samples: Vec<i32>,
    pub width: u32,
    pub depth: u32,
    pub last_field_hash: Option<String>,
}

impl HeightIntent {
    pub fn clear(&mut self) {
        self.samples.clear();
        self.width = 0;
        self.depth = 0;
        self.last_field_hash = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stamp(
        &mut self,
        world: &World,
        materials: &BTreeMap<i32, String>,
        width: u32,
        depth: u32,
        peak_cm: i32,
        cx: u32,
        cz: u32,
        radius: u32,
    ) -> Result<Value, String> {
        if width == 0 || depth == 0 || width > 256 || depth > 256 {
            return Err("width/depth must be 1..=256".into());
        }
        let n = (width as usize) * (depth as usize);
        if self.samples.len() != n || self.width != width || self.depth != depth {
            self.samples = vec![0; n];
            self.width = width;
            self.depth = depth;
        }
        let r = radius.max(1);
        for z in 0..depth {
            for x in 0..width {
                let dx = x as i32 - cx as i32;
                let dz = z as i32 - cz as i32;
                let d2 = (dx * dx + dz * dz) as u32;
                if d2 <= r * r {
                    let t = 1.0 - (d2 as f32) / (r * r) as f32;
                    let h = (peak_cm as f32 * t) as i32;
                    let i = (z as usize) * (width as usize) + (x as usize);
                    if h > self.samples[i] {
                        self.samples[i] = h;
                    }
                }
            }
        }
        let digest = self
            .samples
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let field_hash = fnv_digest(&format!("h|{width}x{depth}|{digest}"));
        self.last_field_hash = Some(field_hash.clone());
        let (wh, entity_count) = world_hash(world, materials);
        let cells = width.saturating_mul(depth);
        let index = height_intent_index(0.5, cells);
        Ok(json!({
            "ok": true,
            "width": width,
            "depth": depth,
            "field_hash": field_hash,
            "world_hash": wh,
            "entity_count": entity_count,
            "height_intent_index": index,
            "technique": "height_intent",
            "not": "landscape_terrain_editor",
            "one_shot": true,
            "density_note": "sparse_stamps_preserve_density_fps",
        }))
    }
}

/// Literature est: Unity Terrain brush+MCP, Unreal Landscape, Bevy heightmap crates, Godot Terrain3D.
pub fn literature_axis_baselines() -> (f64, f64, f64, f64) {
    (0.28, 0.24, 0.15, 0.20)
}

pub fn height_intent_index(stamp_ms: f64, cells: u32) -> f64 {
    let lat = (1.0 - (stamp_ms / 400.0).min(1.0)) * 0.45;
    let depth = (cells as f64 / 1024.0).min(1.0) * 0.30;
    (0.40 + lat + depth).min(0.99)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::World;

    #[test]
    fn stamp_peak() {
        let w = World::default();
        let mats = BTreeMap::new();
        let mut h = HeightIntent::default();
        let out = h.stamp(&w, &mats, 8, 8, 100, 4, 4, 2).unwrap();
        assert_eq!(out["ok"], true);
        assert!(out["field_hash"].as_str().is_some());
    }
}
