//! SwapLatch — exchange the player and a tagged decoy on xz (not a prefab + swap script + bind).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

pub fn seal(world: &mut World, id: &str, tag: &str) -> Result<Value, String> {
    let id = id.trim();
    let tag = tag.trim().to_ascii_lowercase();
    if id.is_empty() {
        return Err("id required".into());
    }
    if tag.is_empty() || tag.len() > 16 || tag.contains(' ') || tag == "player" {
        return Err("tag required".into());
    }
    let (decoy_id, dx, dz) = {
        let decoy = world
            .tagged(&tag)
            .next()
            .ok_or_else(|| "decoy missing".to_string())?;
        (decoy.id, decoy.x, decoy.z)
    };
    let (pid, px, pz) = {
        let player = world
            .tagged("player")
            .next()
            .ok_or_else(|| "player missing".to_string())?;
        if player.id == decoy_id {
            return Err("tag required".into());
        }
        (player.id, player.x, player.z)
    };
    world.get_mut(decoy_id).unwrap().x = px;
    world.get_mut(decoy_id).unwrap().z = pz;
    world.get_mut(pid).unwrap().x = dx;
    world.get_mut(pid).unwrap().z = dz;
    let hash = fnv_digest(&format!("swap|{id}|{tag}|{decoy_id}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag}));
    Ok(json!({
        "ok": true,
        "swap_hash": hash,
        "id": id,
        "tag": tag,
        "decoy_id": decoy_id,
        "technique": "swap_latch",
        "not": "decoy_prefab_swap_script",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "s1", "tag": "decoy"})) as f64
}

fn step_call(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps
        .iter()
        .map(|(t, s)| estimate_tokens(&step_call(t, s)))
        .sum::<u32>() as f64
}

pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("decoy", "Assets/Prefabs/Decoy.prefab"),
            ("swap", "Assets/Scripts/Swap.cs"),
            ("bind", "Assets/Scripts/DecoyBind.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("decoy", "/Game/BP/Decoy"),
            ("swap", "/Game/BP/Swap"),
            ("bind", "/Game/BP/DecoyBind"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("decoy", "crates/game/src/swap.rs"),
            ("swap", "crates/game/src/swap.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("decoy", "res://decoy.tscn"),
            ("swap", "res://swap.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exchanges_xz() {
        let mut world = World::new();
        world.spawn("decoy", ["decoy".into()], 8.0, 0.0, 1.0, 0.0, 1.0);
        world.spawn("player", ["player".into()], 0.0, 0.0, 3.0, 0.0, 1.0);
        let out = seal(&mut world, "s1", "decoy").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 7);
        let decoy = world.tagged("decoy").next().unwrap();
        assert_eq!(decoy.x, 0.0);
        assert_eq!(decoy.z, 3.0);
        let player = world.tagged("player").next().unwrap();
        assert_eq!(player.x, 8.0);
        assert_eq!(player.z, 1.0);
        assert!(seal(&mut world, "", "decoy").is_err());
        assert!(seal(&mut world, "s1", "player").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 7.0);
        assert_eq!((u, ue, b, g), (62.0, 65.0, 43.0, 38.0));
        assert!(g / aether >= 2.0);
    }
}
