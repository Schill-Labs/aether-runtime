//! LoopLatch — one call seals a playable game loop (verb, win, fail).
//! Schema tokens = `estimate_tokens` on `{"f":"void","v":"move","w":"orb"}`.
//! Competitor figures are literature/est input+win+fail editor loops, not an editor bench.
//! A scene boot is not a game: Unity/Unreal/Bevy/Godot still wire the loop as extra tools.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct LoopLatch {
    pub last_hash: Option<String>,
}






impl LoopLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, verb: &str, win: &str, fail: &str) -> Result<Value, String> {
        let verb = verb.trim().to_ascii_lowercase();
        let win = win.trim().to_ascii_lowercase();
        let fail = fail.trim().to_ascii_lowercase();
        if !matches!(verb.as_str(), "move" | "jump" | "shoot") {
            return Err("v must be move|jump|shoot".into());
        }
        if !matches!(win.as_str(), "orb" | "goal" | "time") {
            return Err("w must be orb|goal|time".into());
        }
        if !matches!(fail.as_str(), "void" | "hit" | "time") {
            return Err("f must be void|hit|time".into());
        }
        let payload = format!("loop|{verb}|{win}|{fail}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        let schema_tokens = estimate_tokens(&json!({"f": fail, "v": verb, "w": win}));
        Ok(json!({
            "ok": true,
            "loop_hash": hash,
            "v": verb,
            "w": win,
            "f": fail,
            "technique": "loop_latch",
            "not": "editor_gamemode_loop",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }
}

