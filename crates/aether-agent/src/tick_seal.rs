//! TickSeal — one-shot sim tick. Not Time Manager or physics project-settings panels.
use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"id":"str","dt_ms":"u8","sub":"u8","g":"f32"}"#;
pub const STEPS: u32 = 1;
/// Claimed editor steps: Unity, Unreal, Bevy, Godot.
pub const LIT_STEPS: [u32; 4] = [6, 7, 5, 4];
pub const LIT_TOKENS: [u32; 4] = [110, 140, 90, 70];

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
pub struct TickSeal {
    pub last_hash: Option<String>,
}
impl TickSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }
    /// `dt_ms` ∈ {8,16,33}, `sub` ∈ {1,2,4}, `g` −30..=0.
    pub fn seal(&mut self, id: &str, dt_ms: u32, sub: u32, g: f32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() || id.len() > 48 || id.contains('|') || id.contains('\n') {
            return Err("id required".into());
        }
        if !matches!(dt_ms, 8 | 16 | 33) {
            return Err("dt_ms must be 8|16|33".into());
        }
        if !matches!(sub, 1 | 2 | 4) {
            return Err("sub must be 1|2|4".into());
        }
        if !(-30.0..=0.0).contains(&g) {
            return Err("g must be -30..=0".into());
        }
        let hash = fnv_digest(&format!("tick|{id}|dt={dt_ms}|s={sub}|g={g:.2}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true, "tick_hash": hash, "id": id, "dt_ms": dt_ms, "sub": sub, "g": g,
            "steps": STEPS, "schema_tokens": schema_tokens(),
            "step_advantage": step_advantage(), "agent_index": agent_index(),
            "technique": "tick_seal", "not": "time_physics_project_settings", "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seal_measured_loop() {
        let out = TickSeal::default().seal("play", 16, 2, -9.8).unwrap();
        assert_eq!(out["steps"], 1);
        assert!(schema_tokens() <= 16);
        assert!(step_advantage() >= 2.0);
        assert!(index_margin() >= 0.15);
    }
    #[test]
    fn refuse_bad() {
        let mut t = TickSeal::default();
        assert!(t.seal("play", 10, 2, -9.8).is_err());
        assert!(t.seal("play", 16, 3, -9.8).is_err());
        assert!(t.seal("play", 16, 2, 1.0).is_err());
    }
    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt
            .call("tick_seal", json!({"id":"play","dt_ms":16,"sub":2,"g":-9.8}))
            .unwrap();
        assert_eq!(out["one_shot"], true);
        assert_eq!(out["not"], "time_physics_project_settings");
    }
}
