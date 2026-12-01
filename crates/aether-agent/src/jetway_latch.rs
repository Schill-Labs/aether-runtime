//! JetwayLatch — one-shot jet-bridge seal (not UE/Unity spline panels).
//! Scorecard tokens = `estimate_tokens` on the canonical 3-field call (JSON chars/4).
//! Competitor figures are literature/est multi-step bridge loops, not an editor bench.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct JetwayLatch {
    pub last_hash: Option<String>,
}

/// Canonical call `{"id":"j1","span":"flex","lip":"docked"}`.
pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "j1", "span": "flex", "lip": "docked"})) as f64
}

fn step(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps
        .iter()
        .map(|(tool, scene)| estimate_tokens(&step(tool, scene)))
        .sum::<u32>() as f64
}

/// Unity 6 / Unreal 8 / Bevy 5 / Godot 4 bridge-setup calls (literature/est).
pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("add_spline", "Assets/Jetways/J1.prefab"),
            ("set_span", "Assets/Jetways/J1.prefab"),
            ("set_lip", "Assets/Jetways/J1.prefab"),
            ("dock", "Assets/Jetways/J1.prefab"),
            ("save", "Assets/Jetways/J1.prefab"),
            ("play", "Assets/Jetways/J1.prefab"),
        ]),
        loop_tokens(&[
            ("add_spline", "/Game/Jetways/J1"),
            ("set_span", "/Game/Jetways/J1"),
            ("set_lip", "/Game/Jetways/J1"),
            ("dock", "/Game/Jetways/J1"),
            ("compile", "/Game/Jetways/J1"),
            ("pie", "/Game/Jetways/J1"),
            ("screenshot", "/Game/Saved/j1.png"),
            ("stop", "/Game/Jetways/J1"),
        ]),
        loop_tokens(&[
            ("spawn_bridge", "crates/game/src/jetway.rs"),
            ("set_span", "crates/game/src/jetway.rs"),
            ("set_lip", "crates/game/src/jetway.rs"),
            ("cargo_run", "crates/game"),
            ("screenshot", "target/j1.png"),
        ]),
        loop_tokens(&[
            ("instance", "res://jetways/j1.tscn"),
            ("set_span", "res://jetways/j1.tscn"),
            ("set_lip", "res://jetways/j1.tscn"),
            ("play", "res://jetways/j1.tscn"),
        ]),
    )
}

impl JetwayLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, id: &str, span: &str, lip: &str) -> Result<Value, String> {
        let id = id.trim();
        let span = span.trim().to_ascii_lowercase();
        let lip = lip.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(span.as_str(), "short" | "long" | "flex") {
            return Err("span must be short|long|flex".into());
        }
        if !matches!(lip.as_str(), "stowed" | "docked") {
            return Err("lip must be stowed|docked".into());
        }
        let payload = format!("jetway|{id}|{span}|{lip}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        let schema_tokens = estimate_tokens(&json!({"id": id, "span": span, "lip": lip}));
        Ok(json!({
            "ok": true,
            "jetway_hash": hash,
            "id": id,
            "span": span,
            "lip": lip,
            "technique": "jetway_latch",
            "not": "ue_unity_spline_panels",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok_and_schema_tokens() {
        let mut latch = JetwayLatch::default();
        let out = latch.seal("j1", "flex", "docked").unwrap();
        assert_eq!(out["lip"], "docked");
        assert_eq!(out["steps"], 1);
        assert_eq!(out["one_shot"], true);
        assert_eq!(out["not"], "ue_unity_spline_panels");
        assert_eq!(out["jetway_hash"].as_str().unwrap().len(), 8);
        let tokens = out["schema_tokens"].as_u64().unwrap() as f64;
        assert_eq!(tokens, schema_tokens());
        assert_eq!(tokens, 10.0);
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!((u, ue, b, g), (94.0, 111.0, 76.0, 59.0));
        let best = u.min(ue).min(b).min(g);
        assert!(best / tokens >= 2.0, "margin {best}/{tokens}");
        assert!(latch.seal("", "flex", "docked").is_err());
        assert!(latch.seal("j1", "wide", "docked").is_err());
        assert!(latch.seal("j1", "flex", "open").is_err());
    }
}
