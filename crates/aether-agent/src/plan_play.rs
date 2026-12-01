//! plan_play — one outer call: scene → possess → drive → win.
//!
//! Not a play-mode / PIE / editor loop. The agent sends a scene key.
//! Load, possess, aim, and the tag-proximity check stay inside the call.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

/// Outer agent calls for goal → scene → possess → win.
pub const OUTER_CALLS: f64 = 1.0;

/// Canonical args. `{"s":"demo"}` is the whole schema the agent sends.
pub fn plan_play_schema_tokens() -> f64 {
    estimate_tokens(&json!({ "s": "demo" })) as f64
}

/// literature_agent_workflow_v1 outer calls × one load-scene schema.
/// Floor: those calls reach a scene, not possess + win, so competitor
/// token counts here are understated.
pub fn schema_literature() -> (f64, f64, f64, f64) {
    let step = estimate_tokens(&json!({ "name": "agent_demo" })) as f64;
    let (u, ue, b, g) = steps_literature();
    (u * step, ue * step, b * step, g * step)
}

/// Same literature, plus possess, aim, drive, and a win check (4 calls).
pub fn outer_literature() -> (f64, f64, f64, f64) {
    let (u, ue, b, g) = steps_literature();
    (u + 4.0, ue + 4.0, b + 4.0, g + 4.0)
}

/// Short scene key from a goal string. Keeps the planned args at `{"s":...}`.
pub fn scene_token(goal: &str) -> &'static str {
    let g = goal.to_lowercase();
    if g.contains("neon") {
        "neon"
    } else if g.contains("ember") {
        "ember"
    } else if g.contains("vault") {
        "vault"
    } else if g.contains("arena") {
        "arena"
    } else if g.contains("atrium") {
        "atrium"
    } else {
        "demo"
    }
}

pub fn scene_name(token: &str) -> Result<&'static str, String> {
    match token.trim().to_ascii_lowercase().as_str() {
        "" | "demo" | "agent_demo" | "agent demo" => Ok("agent_demo"),
        "neon" | "neon_yard" | "neon yard" => Ok("neon_yard"),
        "ember" | "ember_field" | "ember field" => Ok("ember_field"),
        "vault" => Ok("vault"),
        "arena" => Ok("arena"),
        "atrium" => Ok("atrium"),
        _ => Err("s must be demo|neon|ember|vault|arena|atrium".into()),
    }
}

/// Yaw so KeyW (`-sin`, `-cos`) points from the pawn at the goal.
pub fn aim_yaw(px: f32, pz: f32, gx: f32, gz: f32) -> f32 {
    let dx = gx - px;
    let dz = gz - pz;
    if dx * dx + dz * dz < 1e-8 {
        return 0.0;
    }
    (-dx).atan2(-dz)
}

pub fn plan_play_reply(won: bool, hash: &str, n: usize) -> Value {
    json!({ "w": if won { 1 } else { 0 }, "h": hash, "n": n })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_is_3_and_beats_editor_loops() {
        assert_eq!(plan_play_schema_tokens(), 3.0);
        assert!(plan_play_schema_tokens() <= 15.0);
        assert_eq!(schema_literature(), (84.0, 96.0, 72.0, 60.0));
        let (_, _, _, godot) = schema_literature();
        assert!(godot / plan_play_schema_tokens() >= 2.0);
        assert_eq!(OUTER_CALLS, 1.0);
        assert_eq!(outer_literature(), (18.0, 20.0, 16.0, 14.0));
        let (_, _, _, gcalls) = outer_literature();
        assert!(gcalls / OUTER_CALLS >= 2.0);
    }

    #[test]
    fn aim_yaw_faces_negative_z() {
        let yaw = aim_yaw(0.0, 10.0, 0.0, -8.0);
        assert!(yaw.abs() < 1e-4, "{yaw}");
    }
}
