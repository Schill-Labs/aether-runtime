//! see_act — one outer round: look, then act. The digest never leaves the call.
//!
//! Possess→win stays `plan_play`. This is the observe→act round that used to be
//! a digest reply plus another tool. Godot/Unreal figures are literature call
//! counts, each charged with `estimate_tokens` (one editor dump + later acts).

use serde_json::{json, Value};

pub fn reply(won: i64, hash: &str) -> Value {
    json!({"w": won, "h": hash})
}

