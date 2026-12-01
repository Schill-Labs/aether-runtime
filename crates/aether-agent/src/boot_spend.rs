//! Outer payload for `boot_playable`.
//!
//! The agent sends `{goal}`. Load, control mode, camera, and observe
//! stay inside the call. Tokens = ceil(JSON chars / 4). Competitors
//! are `steps_literature` × one `editor_play` payload.

use crate::ease::steps_literature;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

/// Default goal the dispatcher uses when `goal` is omitted.
pub fn outer_args() -> Value {
    json!({"goal": "playable demo"})
}

pub fn outer_tokens() -> f64 {
    estimate_tokens(&outer_args()) as f64
}

fn editor_play_tokens() -> f64 {
    estimate_tokens(&json!({"tool": "editor_play", "args": {"scene": "demo"}})) as f64
}

pub fn literature() -> (f64, f64, f64, f64) {
    let per = editor_play_tokens();
    let (u, ue, b, g) = steps_literature();
    (u * per, ue * per, b * per, g * per)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outer_goal_beats_editor_steps() {
        let tokens = outer_tokens();
        assert!(tokens <= 8.0, "{tokens}");
        assert!(tokens < crate::ship_playable::schema_tokens());
        let (u, ue, b, g) = literature();
        for (name, n) in [("unity", u), ("unreal", ue), ("bevy", b), ("godot", g)] {
            assert!(n / tokens >= 2.0, "{name} {n} vs {tokens}");
        }
    }
}
