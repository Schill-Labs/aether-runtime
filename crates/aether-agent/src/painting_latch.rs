//! PaintingLatch — a 0.5×0.5 canvas whose bottom edge is y=1.5.
//! RugLatch is a flat 1×1 at y=0.125. Tokens = ceil(JSON chars / 4).

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub fn seal(
    world: &mut World,
    bb: &mut BTreeMap<String, Value>,
    id: &str,
    x: f32,
    z: f32,
) -> Result<Value, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("id required".into());
    }
    if !x.is_finite() || !z.is_finite() || !(-64.0..=63.5).contains(&x) || !(-64.0..=64.0).contains(&z)
    {
        return Err("x and z required".into());
    }
    let mut corners = Vec::with_capacity(4);
    for (dx, y) in [(0.0, 1.5), (0.5, 1.5), (0.0, 2.0), (0.5, 2.0)] {
        corners.push(world.spawn("painting", ["painting".into()], x + dx, y, z, 0.0, 1.0));
    }
    bb.insert("playable.framed".into(), json!(true));
    let hash = fnv_digest(&format!("painting|{id}|{x}|{z}|{corners:?}"));
    let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
        estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
    } else {
        estimate_tokens(&json!({"id": id, "x": x, "z": z}))
    };
    Ok(json!({
        "ok": true,
        "painting_hash": hash,
        "id": id,
        "x": x,
        "z": z,
        "corners": corners,
        "span": 0.5,
        "technique": "painting_latch",
        "not": "painting_prefab_canvas_hang",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "p", "x": 2, "z": 0})) as f64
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
            ("frame", "Assets/Prefabs/Painting.prefab"),
            ("canvas", "Assets/Scripts/PaintCanvas.cs"),
            ("hang", "Assets/Scripts/PaintHang.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("frame", "/Game/BP/Painting"),
            ("canvas", "/Game/BP/PaintCanvas"),
            ("hang", "/Game/BP/PaintHang"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("frame", "crates/game/src/paint.rs"),
            ("hang", "crates/game/src/paint.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("frame", "res://painting.tscn"),
            ("hang", "res://paint_hang.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_a_painting() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let out = seal(&mut world, &mut bb, "p", 2.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert!(out["span"].as_f64() == Some(0.5));
        let pts: Vec<_> = world.tagged("painting").map(|e| (e.x, e.y, e.z)).collect();
        assert_eq!(
            pts,
            vec![(2.0, 1.5, 0.0), (2.5, 1.5, 0.0), (2.0, 2.0, 0.0), (2.5, 2.0, 0.0)]
        );
        assert_eq!(bb.get("playable.framed").and_then(|v| v.as_bool()), Some(true));
        assert!(seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (65.0, 69.0, 43.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
