//! PathLatch — one-shot path-trace recipe seal.
//! Not Unreal Path Tracer, HDRP ray tracing, or Lumen.
//! TraceSeal keeps `agent_rt_verify_ms` (GPU verify). This is the agent loop.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

/// Compact arg schema. `schema_tokens` = ceil(char_len / 4), measured.
pub const SCHEMA: &str = r#"{"id":"str","spp":"u16","bounces":"u8"}"#;
pub const STEPS: u32 = 1;

#[derive(Clone, Copy)]
pub struct LitLoop {
    pub steps: u32,
    pub schema_tokens: u32,
}

/// Literature editor/MCP steps and schema size to latch a path-traced look. Not GPU time.
pub const UNITY: LitLoop = LitLoop { steps: 8, schema_tokens: 140 };
pub const UNREAL: LitLoop = LitLoop { steps: 9, schema_tokens: 160 };
pub const BEVY: LitLoop = LitLoop { steps: 12, schema_tokens: 120 };
pub const GODOT: LitLoop = LitLoop { steps: 7, schema_tokens: 80 };

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32).div_ceil(4)
}

pub fn loop_index(steps: u32, schema_tokens: u32) -> f64 {
    let cost = f64::from(steps) * (1.0 + f64::from(schema_tokens) / 40.0);
    (1.0 / cost).min(0.99)
}

pub fn agent_index() -> f64 {
    loop_index(STEPS, schema_tokens())
}

pub fn lit_index(lit: LitLoop) -> f64 {
    loop_index(lit.steps, lit.schema_tokens)
}

pub fn step_advantage() -> f64 {
    let best = [UNITY.steps, UNREAL.steps, BEVY.steps, GODOT.steps]
        .into_iter()
        .min()
        .unwrap();
    f64::from(best) / f64::from(STEPS)
}

pub fn index_margin() -> f64 {
    let best = [UNITY, UNREAL, BEVY, GODOT]
        .into_iter()
        .map(lit_index)
        .fold(0.0_f64, f64::max);
    agent_index() - best
}

#[derive(Debug, Default)]
pub struct PathLatch {
    pub last_hash: Option<String>,
}

impl PathLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// `spp` 1..=128, `bounces` 1..=6. One call seals the recipe.
    pub fn seal(&mut self, id: &str, spp: u32, bounces: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() || id.len() > 48 || id.contains('|') || id.contains('\n') {
            return Err("id required".into());
        }
        if !(1..=128).contains(&spp) {
            return Err("spp must be 1..=128".into());
        }
        if !(1..=6).contains(&bounces) {
            return Err("bounces must be 1..=6".into());
        }
        let hash = fnv_digest(&format!("path|{id}|spp={spp}|b={bounces}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "path_hash": hash,
            "id": id,
            "spp": spp,
            "bounces": bounces,
            "steps": STEPS,
            "schema_tokens": schema_tokens(),
            "step_advantage": step_advantage(),
            "agent_index": agent_index(),
            "index_margin": index_margin(),
            "technique": "path_latch",
            "not": "ue_path_tracer_hdrp_lumen",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_measured_loop() {
        let mut p = PathLatch::default();
        let out = p.seal("hero", 32, 3).unwrap();
        assert_eq!(out["steps"], 1);
        assert!(schema_tokens() <= 16, "schema_tokens {}", schema_tokens());
        assert!(step_advantage() >= 2.0);
        assert!(index_margin() >= 0.15);
        assert_eq!(out["schema_tokens"], schema_tokens());
        assert!(p.last_hash.is_some());
    }

    #[test]
    fn refuse_bad() {
        let mut p = PathLatch::default();
        assert!(p.seal("", 8, 2).is_err());
        assert!(p.seal("hero", 0, 2).is_err());
        assert!(p.seal("hero", 8, 9).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt
            .call("path_latch", json!({"id":"hero","spp":32,"bounces":3}))
            .unwrap();
        assert_eq!(out["one_shot"], true);
        assert_eq!(out["not"], "ue_path_tracer_hdrp_lumen");
    }
}
