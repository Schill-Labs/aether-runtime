//! PlayLatch — one-shot playable scene. Not a Unity/Unreal editor loop.
//! Schema tokens = `estimate_tokens` on `{"scene":"neon"}` (JSON chars/4). ≤15.
//! Competitor totals = published `steps_literature` × the same estimator on one editor step.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

/// Canonical agent args. Tool name is the opcode, not part of the payload.
pub fn canonical_args() -> Value {
    json!({"scene": "neon"})
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&canonical_args()) as f64
}

/// Map a short scene key onto the phrase `boot_playable_steps` already understands.
pub fn scene_goal(scene: &str) -> Result<&'static str, String> {
    match scene.trim().to_ascii_lowercase().as_str() {
        "neon" | "neon_yard" => Ok("neon yard"),
        "ember" | "ember_field" => Ok("ember field"),
        "vault" => Ok("vault"),
        "arena" => Ok("arena"),
        "atrium" => Ok("atrium"),
        "demo" | "agent_demo" => Ok("agent demo"),
        _ => Err("scene must be neon|ember|vault|arena|atrium|demo".into()),
    }
}

/// Short key a planner should emit instead of echoing a prose goal.
pub fn scene_key_for_goal(goal: &str) -> &'static str {
    let g = goal.to_ascii_lowercase();
    if g.contains("ember") {
        "ember"
    } else if g.contains("vault") {
        "vault"
    } else if g.contains("arena") {
        "arena"
    } else if g.contains("atrium") {
        "atrium"
    } else if g.contains("demo") {
        "demo"
    } else {
        "neon"
    }
}

fn editor_step_tokens() -> f64 {
    estimate_tokens(&json!({"tool": "editor_step", "args": {"scene": "neon_yard"}})) as f64
}

/// Unity 14 / Unreal 16 / Bevy 12 / Godot 10 steps, each charged with `editor_step_tokens`.
pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    let (u, ue, b, g) = steps_literature();
    let per = editor_step_tokens();
    (u * per, ue * per, b * per, g * per)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_schema_is_at_most_15_and_beats_loops() {
        let tokens = schema_tokens();
        assert_eq!(tokens, 4.0);
        assert!(tokens <= 15.0);
        let prose = estimate_tokens(&json!({"goal": "neon yard with cinematic camera"})) as f64;
        assert!(tokens < prose, "shorter than boot_playable prose {prose}");
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!((u, ue, b, g), (182.0, 208.0, 156.0, 130.0));
        let best = u.min(ue).min(b).min(g);
        assert!(best / tokens >= 2.0, "margin {best}/{tokens}");
        assert_eq!(scene_goal("neon").unwrap(), "neon yard");
        assert!(scene_goal("hangar").is_err());
        assert_eq!(scene_key_for_goal("boot playable"), "neon");
    }
}
