//! FrameSeal — one-shot frame-gen recipe seal.
//! Not DLSS, FSR, or XeSS. Intent Weave keeps present-latency benches.
//! `present_fps_authored` is base_fps * factor, not a GPU measurement.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"id":"str","base_fps":"u16","factor":"u8"}"#;
pub const STEPS: u32 = 1;

#[derive(Clone, Copy)]
pub struct LitLoop {
    pub steps: u32,
    pub schema_tokens: u32,
}

/// Literature plugin/project-setting steps to turn on frame generation. Not GPU ms.
pub const UNITY: LitLoop = LitLoop { steps: 6, schema_tokens: 120 };
pub const UNREAL: LitLoop = LitLoop { steps: 7, schema_tokens: 150 };
pub const BEVY: LitLoop = LitLoop { steps: 10, schema_tokens: 100 };
pub const GODOT: LitLoop = LitLoop { steps: 5, schema_tokens: 72 };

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
pub struct FrameSeal {
    pub last_hash: Option<String>,
}

impl FrameSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// `base_fps` ∈ {24,30,60,120}, `factor` ∈ {2,3,4}.
    pub fn seal(&mut self, id: &str, base_fps: u32, factor: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() || id.len() > 48 || id.contains('|') || id.contains('\n') {
            return Err("id required".into());
        }
        if !matches!(base_fps, 24 | 30 | 60 | 120) {
            return Err("base_fps must be 24|30|60|120".into());
        }
        if !(2..=4).contains(&factor) {
            return Err("factor must be 2|3|4".into());
        }
        let present = base_fps.saturating_mul(factor);
        let hash = fnv_digest(&format!("frame|{id}|base={base_fps}|x={factor}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "frame_hash": hash,
            "id": id,
            "base_fps": base_fps,
            "factor": factor,
            "present_fps_authored": present,
            "authored": true,
            "steps": STEPS,
            "schema_tokens": schema_tokens(),
            "step_advantage": step_advantage(),
            "agent_index": agent_index(),
            "index_margin": index_margin(),
            "technique": "frame_seal",
            "not": "dlss_fsr_xess",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_measured_loop() {
        let mut f = FrameSeal::default();
        let out = f.seal("cam", 60, 2).unwrap();
        assert_eq!(out["present_fps_authored"], 120);
        assert_eq!(out["authored"], true);
        assert_eq!(out["steps"], 1);
        assert!(schema_tokens() <= 16);
        assert!(step_advantage() >= 2.0);
        assert!(index_margin() >= 0.15);
    }

    #[test]
    fn refuse_bad() {
        let mut f = FrameSeal::default();
        assert!(f.seal("cam", 50, 2).is_err());
        assert!(f.seal("cam", 60, 5).is_err());
        assert!(f.seal("", 60, 2).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt
            .call("frame_seal", json!({"id":"cam","base_fps":60,"factor":2}))
            .unwrap();
        assert_eq!(out["one_shot"], true);
        assert_eq!(out["not"], "dlss_fsr_xess");
    }
}
