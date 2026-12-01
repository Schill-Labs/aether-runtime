//! MatLatch — agent PBR material recipe seal (not Shader Graph / Material Editor panels).
//!
//! closes-parity: materials depth · extends agent_gen_ops / photoreal.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct MatLatch {
    pub last_hash: Option<String>,
}

impl MatLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Bind material recipe: id + base_color + roughness + metallic → seal.
    pub fn bind(
        &mut self,
        id: &str,
        base_color: &str,
        roughness: f32,
        metallic: f32,
    ) -> Result<Value, String> {
        let id = id.trim();
        let base_color = base_color.trim();
        if id.is_empty() || base_color.is_empty() {
            return Err("id and base_color required".into());
        }
        if !(0.0..=1.0).contains(&roughness) || !(0.0..=1.0).contains(&metallic) {
            return Err("roughness/metallic must be 0..=1".into());
        }
        let payload = format!("mat|{id}|{base_color}|{roughness:.4}|{metallic:.4}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "mat_hash": hash,
            "id": id,
            "roughness": roughness,
            "metallic": metallic,
            "technique": "mat_latch",
            "not": "shader_graph_material_editor",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bind_ok() {
        let mut m = MatLatch::default();
        let out = m.bind("neon_metal", "#33ffcc", 0.25, 0.8).unwrap();
        assert_eq!(out["ok"], true);
        assert!((out["metallic"].as_f64().unwrap() - 0.8).abs() < 1e-5);
    }
}
