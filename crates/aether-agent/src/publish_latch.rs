//! PublishLatch — one-shot pack of the current playable (not a build/cook/upload).
//! Distinct from SparkPath, which boots from a prompt. This seals the world that is already up.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::{fnv_digest, world_hash};
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub fn publish_pack(
    world: &World,
    materials: &BTreeMap<i32, String>,
    id: &str,
    name: &str,
) -> Result<Value, String> {
    let id = id.trim();
    let name = name.trim();
    if id.is_empty() {
        return Err("id required".into());
    }
    if name.is_empty() || name.len() > 32 || name.contains(' ') {
        return Err("name required".into());
    }
    let (world_hash, entity_count) = world_hash(world, materials);
    let publish_hash = fnv_digest(&format!("publish|{id}|{name}|{world_hash}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "name": name}));
    Ok(json!({
        "ok": true,
        "publish_hash": publish_hash,
        "id": id,
        "name": name,
        "world_hash": world_hash,
        "entity_count": entity_count,
        "package": {
            "format": "aether.playable.v1",
            "name": name,
            "world_hash": world_hash,
            "publishable": true,
        },
        "technique": "publish_latch",
        "not": "build_cook_addressables_upload",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "pub", "name": "orb_rush"})) as f64
}

fn step(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps.iter().map(|(t, s)| estimate_tokens(&step(t, s))).sum::<u32>() as f64
}

pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("build", "Assets/Build/Player.asset"),
            ("cook", "Assets/Addressables/Content.asset"),
            ("profile", "ProjectSettings/EditorBuildSettings.asset"),
            ("upload", "Builds/Player"),
            ("version", "ProjectSettings/ProjectSettings.asset"),
        ]),
        loop_tokens(&[
            ("cook", "/Game/Build/Cook"),
            ("package", "/Game/Build/Package"),
            ("chunk", "/Game/Build/Chunks"),
            ("upload", "/Game/Build/Ship"),
            ("version", "/Game/Build/Version"),
            ("pie", "/Game/Maps/Ship"),
        ]),
        loop_tokens(&[
            ("build", "crates/game"),
            ("pack", "target/release"),
            ("manifest", "target/pack.json"),
            ("cargo_build", "crates/game"),
        ]),
        loop_tokens(&[
            ("export", "export_presets.cfg"),
            ("pack", "export/game.pck"),
            ("version", "export/version.txt"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_current_world() {
        let world = World::new();
        let mats = BTreeMap::new();
        let out = publish_pack(&world, &mats, "pub", "orb_rush").unwrap();
        assert_eq!(out["schema_tokens"], 8);
        assert_eq!(out["steps"], 1);
        assert_eq!(out["package"]["publishable"], true);
        assert_eq!(out["world_hash"].as_str().unwrap().len(), 8);
        assert!(publish_pack(&world, &mats, "", "orb_rush").is_err());
        assert!(publish_pack(&world, &mats, "pub", "bad name").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 8.0);
        assert_eq!((u, ue, b, g), (85.0, 84.0, 53.0, 54.0));
        assert!(b / aether >= 2.0);
    }
}
