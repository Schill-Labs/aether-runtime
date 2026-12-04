//! ship_act — pack a playable, return the first observe as `{s,n}` only.
//!
//! Not a Godot pack export plus a scene inspect. Card tokens = `estimate_tokens`
//! on `{"s":"demo","n":4}` (JSON chars/4), capped at 10.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[allow(dead_code)]
pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "aaa"})) as f64
}


pub fn card(scene: &str, n: usize) -> Value {
    json!({"s": short_scene(scene), "n": n})
}

pub fn short_scene(scene: &str) -> &str {
    if scene.starts_with("neon") {
        "neon"
    } else if scene.starts_with("agent") || scene == "demo" {
        "demo"
    } else if scene.starts_with("ember") {
        "ember"
    } else if scene.starts_with("vault") {
        "vault"
    } else if scene.starts_with("arena") {
        "arena"
    } else if scene.starts_with("atrium") {
        "atrium"
    } else {
        "demo"
    }
}



