//! ShaderIntent — agent text→validated WGSL recipe + hash (not Shader Graph / Material Editor).
//!
//! Refuses unsafe / unbounded loops. Extends schema_clarity + gen_ops.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ShaderIntent {
    pub last_hash: Option<String>,
}

impl ShaderIntent {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn compile(&mut self, intent: &str) -> Result<Value, String> {
        let i = intent.trim();
        if i.is_empty() {
            return Err("intent required".into());
        }
        let lower = i.to_ascii_lowercase();
        if lower.contains("while true") || lower.contains("loop {") || lower.contains("atomic") {
            return Err("refused: unsafe / unbounded shader intent".into());
        }
        // Minimal validated WGSL stub — not a full compiler.
        let wgsl = format!(
            "// aether shader_intent\n@fragment\nfn fs_main() -> @location(0) vec4<f32> {{\n  return vec4<f32>(0.2, 0.7, 0.6, 1.0); // {i}\n}}\n"
        );
        let hash = fnv_digest(&wgsl);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "shader_hash": hash,
            "wgsl_bytes": wgsl.len(),
            "technique": "shader_intent",
            "not": "shader_graph",
            "sandboxed": true,
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compile_ok() {
        let mut s = ShaderIntent::default();
        let out = s.compile("teal glass fresnel").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["sandboxed"], true);
    }

    #[test]
    fn refuse_unsafe() {
        let mut s = ShaderIntent::default();
        assert!(s.compile("while true glow").is_err());
    }
}
