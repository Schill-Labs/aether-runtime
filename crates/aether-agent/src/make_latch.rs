//! MakeLatch — craft recipe `ax` by spending one `ore` (not a recipe asset + station + cost UI).
//! `craft_latch` on main is the hash seal. This one consumes the ore and spawns the item.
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
    recipe: &str,
) -> Result<Value, String> {
    let id = id.trim();
    let recipe = recipe.trim().to_ascii_lowercase();
    if id.is_empty() {
        return Err("id required".into());
    }
    if recipe != "ax" {
        return Err("recipe required".into());
    }
    let ore = world
        .tagged("ore")
        .next()
        .map(|e| e.id)
        .ok_or_else(|| "need ore".to_string())?;
    if !world.remove(ore) {
        return Err("need ore".into());
    }
    let made = world.spawn("ax", ["ax".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
    bb.insert("playable.crafted".into(), json!(recipe));
    let hash = fnv_digest(&format!("make|{id}|{recipe}|{made}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "recipe": recipe}));
    Ok(json!({
        "ok": true,
        "make_hash": hash,
        "id": id,
        "recipe": recipe,
        "item_id": made,
        "spent": ore,
        "technique": "make_latch",
        "not": "recipe_asset_station_cost_ui",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "c", "recipe": "ax"})) as f64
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
            ("recipe", "Assets/Data/Ax.asset"),
            ("station", "Assets/Scripts/CraftStation.cs"),
            ("cost", "Assets/Scripts/CraftCost.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("recipe", "/Game/Data/Ax"),
            ("station", "/Game/BP/CraftStation"),
            ("cost", "/Game/BP/CraftCost"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("recipe", "crates/game/src/craft.rs"),
            ("cost", "crates/game/src/craft.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("recipe", "res://ax.tres"),
            ("station", "res://craft_station.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spends_ore_for_ax() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let ore = world.spawn("ore", ["ore".into()], 1.0, 0.0, 0.0, 0.0, 1.0);
        let out = seal(&mut world, &mut bb, "c", "ax").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["spent"], ore);
        assert!(world.get(ore).is_none());
        let ax = world.tagged("ax").next().unwrap();
        assert_eq!(out["item_id"], ax.id);
        assert_eq!(bb.get("playable.crafted").and_then(|v| v.as_str()), Some("ax"));
        assert!(seal(&mut world, &mut bb, "c", "ax").is_err());
        assert!(seal(&mut world, &mut bb, "c", "bow").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (63.0, 68.0, 44.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
