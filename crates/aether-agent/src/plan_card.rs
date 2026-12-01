//! PlanCard — compact plan line instead of a multi-tool plan dump.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct PlanCard {
    pub last_hash: Option<String>,
}

impl PlanCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, goal: &str) -> Result<Value, String> {
        let goal = goal.trim();
        if goal.is_empty() || goal.len() > 64 {
            return Err("goal must be 1..=64 chars".into());
        }
        let line = plan_line(goal);
        let tokens = plan_tokens(&line);
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "goal": goal,
            "line": line,
            "plan_tokens": tokens,
            "plan_hash": hash,
            "technique": "plan_card",
            "not": "multi_tool_plan_dump",
            "one_shot": true,
        }))
    }
}

fn plan_line(goal: &str) -> String {
    let g = goal.to_ascii_lowercase();
    if g.contains("play") {
        "boot".into()
    } else if g.contains("look") || g.contains("see") {
        "observe".into()
    } else {
        "boot|observe".into()
    }
}

pub fn plan_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

/// Plan dumps: Unity MCP step list, UE tool chain, Bevy schedule, Godot call sequence.
pub fn literature_plan_tokens() -> (f64, f64, f64, f64) {
    (120.0, 110.0, 70.0, 85.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_is_one_step() {
        let mut p = PlanCard::default();
        let out = p.card("play").unwrap();
        assert_eq!(out["line"], "boot");
        assert_eq!(out["plan_tokens"], 1);
    }
}
