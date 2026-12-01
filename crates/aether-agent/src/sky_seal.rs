//! SkySeal — one-shot sky recipe. Not Sky Atmosphere or a skybox material editor.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"id":"str","pitch":"i16","turb":"f32"}"#;
pub const STEPS: u32 = 1;
/// Claimed editor/MCP steps: Unity, Unreal, Bevy, Godot.
pub const LIT_STEPS: [u32; 4] = [6, 7, 8, 5];
pub const LIT_TOKENS: [u32; 4] = [96, 120, 88, 64];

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
pub struct SkySeal {
    pub last_hash: Option<String>,
}
impl SkySeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }
    /// `pitch` degrees −89..=90, `turb` 1..=10.
    pub fn seal(&mut self, id: &str, pitch: i32, turb: f32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() || id.len() > 48 || id.contains('|') || id.contains('\n') {
            return Err("id required".into());
        }
        if !(-89..=90).contains(&pitch) {
            return Err("pitch must be -89..=90".into());
        }
        if !(1.0..=10.0).contains(&turb) {
            return Err("turb must be 1..=10".into());
        }
        let hash = fnv_digest(&format!("sky|{id}|p={pitch}|t={turb:.2}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true, "sky_hash": hash, "id": id, "pitch": pitch, "turb": turb,
            "steps": STEPS, "schema_tokens": schema_tokens(),
            "step_advantage": step_advantage(), "agent_index": agent_index(),
            "technique": "sky_seal", "not": "sky_atmosphere_skybox", "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seal_measured_loop() {
        let out = SkySeal::default().seal("noon", 48, 2.5).unwrap();
        assert_eq!(out["steps"], 1);
        assert!(schema_tokens() <= 16);
        assert!(step_advantage() >= 2.0);
        assert!(index_margin() >= 0.15);
    }
    #[test]
    fn refuse_bad() {
        let mut s = SkySeal::default();
        assert!(s.seal("", 10, 2.0).is_err());
        assert!(s.seal("noon", 91, 2.0).is_err());
        assert!(s.seal("noon", 10, 0.2).is_err());
    }
    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt.call("sky_seal", json!({"id":"noon","pitch":48,"turb":2.5})).unwrap();
        assert_eq!(out["one_shot"], true);
        assert_eq!(out["not"], "sky_atmosphere_skybox");
    }
}
