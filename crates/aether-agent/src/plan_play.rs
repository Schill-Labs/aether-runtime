//! plan_play — one outer call: scene → possess → drive → win.
//!
//! Not a play-mode / PIE / editor loop. The agent sends a scene key.
//! Load, possess, aim, and the tag-proximity check stay inside the call.

use serde_json::{json, Value};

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
    fn aim_yaw_faces_negative_z() {
        let yaw = aim_yaw(0.0, 10.0, 0.0, -8.0);
        assert!(yaw.abs() < 1e-4, "{yaw}");
    }
}
