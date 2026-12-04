//! build_round — one call: goal → compose → play → observe card.
//!
//! The compose result, the sim, and the digest stay inside. The reply is
//! `{"s":"yard","n":12}` (JSON chars/4), capped at 12. Godot pays four editor
//! panels for the same pass. Literature paths, same estimator.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[allow(dead_code)]
pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"g": "yard"})) as f64
}


pub fn card(label: &str, n: usize) -> Value {
    json!({"s": label, "n": n})
}

pub fn compose_prompt(goal: &str) -> String {
    match goal.trim().to_ascii_lowercase().as_str() {
        "yard" => "12 golden monoliths".into(),
        "arena" => "8 orbs".into(),
        "vault" => "6 crystals".into(),
        other => other.to_string(),
    }
}

pub fn label_for(goal: &str) -> &'static str {
    let g = goal.to_ascii_lowercase();
    if g.contains("arena") || g.contains("orb") {
        "arena"
    } else if g.contains("vault") || g.contains("crystal") {
        "vault"
    } else {
        "yard"
    }
}




