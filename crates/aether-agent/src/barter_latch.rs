//! BarterLatch — spend one tagged item and receive another (not a give + take + trade UI).
//! `trade_latch` on main is the economy seal. {id, give, take} cannot fit in 6 tokens:
//! one-letter names are 8. Still well under the literature loops.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn tag_ok(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= 16 && !tag.contains(' ') && tag != "player"
}

pub fn seal(
    world: &mut World,
    bb: &mut BTreeMap<String, Value>,
    id: &str,
    give: &str,
    take: &str,
) -> Result<Value, String> {
    let id = id.trim();
    let give = give.trim().to_ascii_lowercase();
    let take = take.trim().to_ascii_lowercase();
    if id.is_empty() {
        return Err("id required".into());
    }
    if !tag_ok(&give) || !tag_ok(&take) || give == take {
        return Err("give and take required".into());
    }
    let (spent, x, z) = world
        .tagged(&give)
        .next()
        .map(|e| (e.id, e.x, e.z))
        .ok_or_else(|| "give missing".to_string())?;
    if !world.remove(spent) {
        return Err("give missing".into());
    }
    let got = world.spawn(&take, [take.clone()], x, 0.0, z, 0.0, 1.0);
    bb.insert("playable.traded".into(), json!({"give": give, "take": take}));
    let hash = fnv_digest(&format!("barter|{id}|{give}|{take}|{got}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "give": give, "take": take}));
    Ok(json!({
        "ok": true,
        "barter_hash": hash,
        "id": id,
        "give": give,
        "take": take,
        "spent": spent,
        "got": got,
        "technique": "barter_latch",
        "not": "give_take_trade_ui",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "t", "give": "a", "take": "b"})) as f64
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
            ("give", "Assets/Scripts/TradeGive.cs"),
            ("take", "Assets/Scripts/TradeTake.cs"),
            ("ui", "Assets/Scripts/TradeUI.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("give", "/Game/BP/TradeGive"),
            ("take", "/Game/BP/TradeTake"),
            ("ui", "/Game/BP/TradeUI"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("give", "crates/game/src/trade.rs"),
            ("take", "crates/game/src/trade.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("give", "res://trade_give.gd"),
            ("take", "res://trade_take.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_give_for_take() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let item = world.spawn("a", ["a".into()], 3.0, 1.0, 2.0, 0.0, 1.0);
        let out = seal(&mut world, &mut bb, "t", "a", "b").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 8);
        assert_eq!(out["spent"], item);
        assert!(world.get(item).is_none());
        let got = world.tagged("b").next().unwrap();
        assert_eq!(got.x, 3.0);
        assert_eq!(got.z, 2.0);
        assert_eq!(bb["playable.traded"]["give"], "a");
        assert_eq!(bb["playable.traded"]["take"], "b");
        assert!(seal(&mut world, &mut bb, "t", "a", "b").is_err());
        assert!(seal(&mut world, &mut bb, "t", "b", "b").is_err());
        let aether = schema_tokens();
        let (u, ue, be, g) = literature_token_baselines();
        assert_eq!(aether, 8.0);
        assert_eq!((u, ue, be, g), (62.0, 67.0, 43.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
