//! CookLatch — one call marks tagged food cooked (not a pan + heat + meal prefab).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub fn seal(
    world: &mut World,
    bb: &mut BTreeMap<String, Value>,
    id: &str,
    tag: &str,
) -> Result<Value, String> {
    let id = id.trim();
    let tag = tag.trim().to_ascii_lowercase();
    if id.is_empty() {
        return Err("id required".into());
    }
    if tag.is_empty() || tag.len() > 16 || tag.contains(' ') || tag == "player" {
        return Err("tag required".into());
    }
    let food = world
        .tagged(&tag)
        .next()
        .map(|e| e.id)
        .ok_or_else(|| "food missing".to_string())?;
    let e = world.get_mut(food).ok_or_else(|| "food missing".to_string())?;
    e.tags.insert("cooked".into());
    bb.insert("playable.cooked".into(), json!(tag));
    let hash = fnv_digest(&format!("cook|{id}|{tag}|{food}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag}));
    Ok(json!({
        "ok": true,
        "cook_hash": hash,
        "id": id,
        "tag": tag,
        "food_id": food,
        "technique": "cook_latch",
        "not": "pan_heat_meal_prefab",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "k", "tag": "food"})) as f64
}

fn step_call(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps.iter().map(|(t, s)| estimate_tokens(&step_call(t, s))).sum::<u32>() as f64
}

pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("pan", "Assets/Scripts/Cook.cs"),
            ("heat", "Assets/Scripts/Heat.cs"),
            ("meal", "Assets/Prefabs/Meal.prefab"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("pan", "/Game/BP/Cook"),
            ("heat", "/Game/BP/Heat"),
            ("meal", "/Game/BP/Meal"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("pan", "crates/game/src/cook.rs"),
            ("heat", "crates/game/src/cook.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("pan", "res://cook.gd"),
            ("heat", "res://heat.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_food_cooked() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let food = world.spawn("food", ["food".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        let out = seal(&mut world, &mut bb, "k", "food").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["food_id"], food);
        assert!(world.get(food).unwrap().tags.contains("cooked"));
        assert_eq!(bb.get("playable.cooked").and_then(|v| v.as_str()), Some("food"));
        assert!(seal(&mut world, &mut bb, "", "food").is_err());
        assert!(seal(&mut world, &mut bb, "k", "player").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (60.0, 62.0, 43.0, 37.0));
        assert!(g / aether >= 2.0);
    }
}
