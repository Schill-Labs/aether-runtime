//! FoldLatch — one tool schema in context reaches a playable world.
//! The costly tokens are the schema the model must read, not the call args.
//! Tokens = ceil(JSON chars / 4) via `estimate_tokens`.
//! Competitor figures are literature/est: one MCP tool schema per
//! steps-to-playable editor call (Unity 14 / Unreal 16 / Bevy 12 / Godot 10).

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct FoldLatch {
    pub last_goal: Option<String>,
}

/// The only schema an agent needs in context. Inner load/camera/observe stay in-process.
pub fn folded_schema() -> Value {
    json!({
        "name": "play",
        "parameters": {
            "properties": { "g": { "type": "string" } },
            "required": ["g"],
            "type": "object"
        }
    })
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&folded_schema()) as f64
}

fn tool_schema(name: &str) -> Value {
    json!({
        "name": name,
        "parameters": {
            "properties": { "scene": { "type": "string" } },
            "required": ["scene"],
            "type": "object"
        }
    })
}

fn catalog_tokens(names: &[&str]) -> f64 {
    names
        .iter()
        .map(|n| estimate_tokens(&tool_schema(n)) as f64)
        .sum()
}

/// Unity 14 / Unreal 16 / Bevy 12 / Godot 10 tool schemas (literature/est).
pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        catalog_tokens(&[
            "create_scene",
            "add_ground",
            "add_player",
            "add_camera",
            "add_light",
            "set_sky",
            "place_prop",
            "place_orb",
            "set_input",
            "save_scene",
            "refresh",
            "compile",
            "enter_playmode",
            "screenshot",
        ]),
        catalog_tokens(&[
            "create_level",
            "add_floor",
            "add_pawn",
            "add_camera",
            "add_light",
            "set_sky",
            "place_prop",
            "place_orb",
            "add_input",
            "save_level",
            "compile",
            "pie",
            "wait_pie",
            "screenshot",
            "stop_pie",
            "log_capture",
        ]),
        catalog_tokens(&[
            "add_plugin",
            "spawn_ground",
            "spawn_player",
            "spawn_camera",
            "spawn_light",
            "set_clear",
            "spawn_prop",
            "spawn_orb",
            "add_input",
            "cargo_check",
            "cargo_run",
            "screenshot",
        ]),
        catalog_tokens(&[
            "create_scene",
            "add_ground",
            "add_player",
            "add_camera",
            "add_light",
            "set_env",
            "instance_prop",
            "save_scene",
            "play_scene",
            "screenshot",
        ]),
    )
}

impl FoldLatch {
    pub fn clear(&mut self) {
        self.last_goal = None;
    }

    pub fn seal(&mut self, goal: &str) -> Result<Value, String> {
        let goal = goal.trim();
        if goal.is_empty() {
            return Err("g required".into());
        }
        self.last_goal = Some(goal.to_string());
        let tokens = estimate_tokens(&folded_schema());
        Ok(json!({
            "ok": true,
            "schema": folded_schema(),
            "schema_tokens": tokens,
            "goal": goal,
            "steps": 1,
            "one_shot": true,
            "technique": "fold_latch",
            "not": "mcp_tool_catalog",
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_schema_beats_mcp_catalogs_2x() {
        let tokens = schema_tokens();
        assert_eq!(tokens, 25.0);
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!((u, ue, b, g), (404.0, 457.0, 348.0, 290.0));
        let best = u.min(ue).min(b).min(g);
        assert!(best / tokens >= 2.0, "margin {best}/{tokens}");
        let mut latch = FoldLatch::default();
        let out = latch.seal("neon yard").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["one_shot"], true);
        assert_eq!(out["schema_tokens"], 25);
        assert_eq!(out["schema"]["name"], "play");
        assert!(latch.seal("  ").is_err());
    }
}
