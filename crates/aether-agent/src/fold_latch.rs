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

