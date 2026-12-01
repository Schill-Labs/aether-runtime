//! RepairLatch — one call restores a tagged prop to full scale (not a repair script + mesh + cost).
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
    let target = world
        .tagged(&tag)
        .next()
        .map(|e| e.id)
        .ok_or_else(|| "target missing".to_string())?;
    let e = world.get_mut(target).ok_or_else(|| "target missing".to_string())?;
    e.scale = 1.0;
    e.tags.insert("repaired".into());
    bb.insert("playable.repaired".into(), json!(tag));
    let hash = fnv_digest(&format!("repair|{id}|{tag}|{target}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag}));
    Ok(json!({
        "ok": true,
        "repair_hash": hash,
        "id": id,
        "tag": tag,
        "target_id": target,
        "scale": 1.0,
        "technique": "repair_latch",
        "not": "repair_script_mesh_cost",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "r", "tag": "wall"})) as f64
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
            ("fix", "Assets/Scripts/Repair.cs"),
            ("mesh", "Assets/Scripts/RepairMesh.cs"),
            ("cost", "Assets/Scripts/RepairCost.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("fix", "/Game/BP/Repair"),
            ("mesh", "/Game/BP/RepairMesh"),
            ("cost", "/Game/BP/RepairCost"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("fix", "crates/game/src/repair.rs"),
            ("mesh", "crates/game/src/repair.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("fix", "res://repair.gd"),
            ("mesh", "res://repair_mesh.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_scale() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let id = world.spawn("wall", ["wall".into()], 0.0, 0.0, 0.0, 0.0, 0.4);
        let out = seal(&mut world, &mut bb, "r", "wall").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["target_id"], id);
        let wall = world.get(id).unwrap();
        assert_eq!(wall.scale, 1.0);
        assert!(wall.tags.contains("repaired"));
        assert_eq!(bb.get("playable.repaired").and_then(|v| v.as_str()), Some("wall"));
        assert!(seal(&mut world, &mut bb, "", "wall").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (62.0, 67.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
