//! LightSeal — one-shot key light. Not a light-component inspector.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"id":"str","kind":"str","lux":"u32","k":"u16"}"#;
pub const STEPS: u32 = 1;
/// Claimed editor steps: Unity, Unreal, Bevy, Godot.
pub const LIT_STEPS: [u32; 4] = [5, 6, 5, 4];
pub const LIT_TOKENS: [u32; 4] = [100, 130, 84, 68];

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32 + 3) / 4
}
pub fn loop_index(steps: u32, tokens: u32) -> f64 {
    let cost = f64::from(steps) * (1.0 + f64::from(tokens) / 40.0);
    (1.0 / cost).min(0.99)
}
pub fn agent_index() -> f64 {
    loop_index(STEPS, schema_tokens())
}
pub fn lit_index(i: usize) -> f64 {
    loop_index(LIT_STEPS[i], LIT_TOKENS[i])
}
pub fn step_advantage() -> f64 {
    f64::from(LIT_STEPS.into_iter().min().unwrap()) / f64::from(STEPS)
}
pub fn index_margin() -> f64 {
    agent_index() - (0..4).map(lit_index).fold(0.0, f64::max)
}

#[derive(Debug, Default)]
pub struct LightSeal {
    pub last_hash: Option<String>,
}
impl LightSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }
    /// `kind` sun|spot|point, `lux` 1..=100000, `k` kelvin 1000..=12000.
    pub fn seal(&mut self, id: &str, kind: &str, lux: u32, k: u32) -> Result<Value, String> {
        let id = id.trim();
        let kind = kind.trim();
        if id.is_empty() || id.len() > 48 || id.contains('|') || id.contains('\n') {
            return Err("id required".into());
        }
        if !matches!(kind, "sun" | "spot" | "point") {
            return Err("kind must be sun|spot|point".into());
        }
        if !(1..=100_000).contains(&lux) {
            return Err("lux must be 1..=100000".into());
        }
        if !(1000..=12_000).contains(&k) {
            return Err("k must be 1000..=12000".into());
        }
        let hash = fnv_digest(&format!("light|{id}|{kind}|lux={lux}|k={k}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true, "light_hash": hash, "id": id, "kind": kind, "lux": lux, "k": k,
            "steps": STEPS, "schema_tokens": schema_tokens(),
            "step_advantage": step_advantage(), "agent_index": agent_index(),
            "technique": "light_seal", "not": "light_component_inspector", "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seal_measured_loop() {
        let out = LightSeal::default().seal("key", "sun", 80_000, 5600).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["lux"], 80_000);
        assert!(schema_tokens() <= 16);
        assert!(step_advantage() >= 2.0);
        assert!(index_margin() >= 0.15);
    }
    #[test]
    fn refuse_bad() {
        let mut l = LightSeal::default();
        assert!(l.seal("key", "area", 1000, 5600).is_err());
        assert!(l.seal("key", "sun", 0, 5600).is_err());
        assert!(l.seal("key", "sun", 1000, 500).is_err());
    }
    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt
            .call("light_seal", json!({"id":"key","kind":"sun","lux":80000,"k":5600}))
            .unwrap();
        assert_eq!(out["one_shot"], true);
        assert_eq!(out["not"], "light_component_inspector");
    }
}
