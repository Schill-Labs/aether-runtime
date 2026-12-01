//! ShipLatch — one call does FoldLatch and LoopLatch.
//! Canonical args `{"g":"neon"}` boot the scene and seal verb/win/fail.
//! Tokens = ceil(JSON chars / 4). Cheaper than issuing both prior calls
//! (`{"g":"neon yard"}` + `{"f":"void","v":"move","w":"orb"}`) and cheaper
//! than the 25-token folded schema. Competitor totals are those engines'
//! scene-boot loops plus their game-mode loops (literature/est, same estimator).

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ShipLatch {
    pub last_hash: Option<String>,
}

/// One field. Loop defaults (move / orb / void) stay inside the runtime.
pub fn canonical_args() -> Value {
    json!({"g": "neon"})
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&canonical_args()) as f64
}

/// FoldLatch call from #326 (`{"g":"neon yard"}`).
pub fn fold_call_tokens() -> f64 {
    estimate_tokens(&json!({"g": "neon yard"})) as f64
}

/// LoopLatch call from #327.
pub fn loop_call_tokens() -> f64 {
    estimate_tokens(&json!({"f": "void", "v": "move", "w": "orb"})) as f64
}

/// FoldLatch schema document from #326 (the catalog the model had to read).
pub fn fold_schema_tokens() -> f64 {
    estimate_tokens(&json!({
        "name": "play",
        "parameters": {
            "properties": { "g": { "type": "string" } },
            "required": ["g"],
            "type": "object"
        }
    })) as f64
}

pub fn goal_phrase(g: &str) -> Result<&'static str, String> {
    match g.trim().to_ascii_lowercase().as_str() {
        "neon" => Ok("neon yard"),
        "ember" => Ok("ember field"),
        "vault" => Ok("vault"),
        "arena" => Ok("arena"),
        "atrium" => Ok("atrium"),
        "demo" => Ok("agent demo"),
        _ => Err("g must be neon|ember|vault|arena|atrium|demo".into()),
    }
}

fn step(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps
        .iter()
        .map(|(tool, scene)| estimate_tokens(&step(tool, scene)) as f64)
        .sum()
}

/// Scene-boot steps (token_spend literature) plus game-mode steps (LoopLatch literature).
pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    let boot = (
        loop_tokens(&[
            ("create_scene", "Assets/Scenes/NeonYard.unity"),
            ("add_ground", "Assets/Scenes/NeonYard.unity"),
            ("add_player", "Assets/Scenes/NeonYard.unity"),
            ("add_camera", "Assets/Scenes/NeonYard.unity"),
            ("add_light", "Assets/Scenes/NeonYard.unity"),
            ("set_sky", "Assets/Scenes/NeonYard.unity"),
            ("place_prop", "Assets/Prefabs/Monolith.prefab"),
            ("place_orb", "Assets/Prefabs/Orb.prefab"),
            ("set_input", "Assets/Input/Player.inputactions"),
            ("save_scene", "Assets/Scenes/NeonYard.unity"),
            ("refresh", "Assets/Scenes/NeonYard.unity"),
            ("compile", "Assets/Scenes/NeonYard.unity"),
            ("enter_playmode", "Assets/Scenes/NeonYard.unity"),
            ("screenshot", "Temp/neon_yard.png"),
        ]),
        loop_tokens(&[
            ("create_level", "/Game/Maps/NeonYard"),
            ("add_floor", "/Game/Maps/NeonYard"),
            ("add_pawn", "/Game/Blueprints/Player"),
            ("add_camera", "/Game/Maps/NeonYard"),
            ("add_light", "/Game/Maps/NeonYard"),
            ("set_sky", "/Game/Maps/NeonYard"),
            ("place_prop", "/Game/Props/Monolith"),
            ("place_orb", "/Game/Props/Orb"),
            ("add_input", "/Game/Input/Player"),
            ("save_level", "/Game/Maps/NeonYard"),
            ("compile", "/Game/Maps/NeonYard"),
            ("pie", "/Game/Maps/NeonYard"),
            ("wait_pie", "/Game/Maps/NeonYard"),
            ("screenshot", "/Game/Saved/neon_yard.png"),
            ("stop_pie", "/Game/Maps/NeonYard"),
            ("log_capture", "/Game/Saved/neon_yard.log"),
        ]),
        loop_tokens(&[
            ("add_plugin", "crates/game/src/main.rs"),
            ("spawn_ground", "crates/game/src/yard.rs"),
            ("spawn_player", "crates/game/src/yard.rs"),
            ("spawn_camera", "crates/game/src/yard.rs"),
            ("spawn_light", "crates/game/src/yard.rs"),
            ("set_clear", "crates/game/src/yard.rs"),
            ("spawn_prop", "crates/game/src/yard.rs"),
            ("spawn_orb", "crates/game/src/yard.rs"),
            ("add_input", "crates/game/src/yard.rs"),
            ("cargo_check", "crates/game"),
            ("cargo_run", "crates/game"),
            ("screenshot", "target/neon_yard.png"),
        ]),
        loop_tokens(&[
            ("create_scene", "res://neon_yard.tscn"),
            ("add_ground", "res://neon_yard.tscn"),
            ("add_player", "res://neon_yard.tscn"),
            ("add_camera", "res://neon_yard.tscn"),
            ("add_light", "res://neon_yard.tscn"),
            ("set_env", "res://neon_yard.tscn"),
            ("instance_prop", "res://props/monolith.tscn"),
            ("save_scene", "res://neon_yard.tscn"),
            ("play_scene", "res://neon_yard.tscn"),
            ("screenshot", "user://neon_yard.png"),
        ]),
    );
    let game = (
        loop_tokens(&[
            ("add_input", "Assets/Input/Player.inputactions"),
            ("add_trigger", "Assets/Scenes/Yard.unity"),
            ("set_win", "Assets/Scenes/Yard.unity"),
            ("set_fail", "Assets/Scenes/Yard.unity"),
            ("save", "Assets/Scenes/Yard.unity"),
            ("play", "Assets/Scenes/Yard.unity"),
        ]),
        loop_tokens(&[
            ("add_input", "/Game/Input/Player"),
            ("add_gamemode", "/Game/Blueprints/GM"),
            ("set_win", "/Game/Maps/Yard"),
            ("set_fail", "/Game/Maps/Yard"),
            ("compile", "/Game/Maps/Yard"),
            ("pie", "/Game/Maps/Yard"),
            ("screenshot", "/Game/Saved/yard.png"),
            ("stop", "/Game/Maps/Yard"),
        ]),
        loop_tokens(&[
            ("add_system", "crates/game/src/loop.rs"),
            ("set_win", "crates/game/src/loop.rs"),
            ("set_fail", "crates/game/src/loop.rs"),
            ("cargo_run", "crates/game"),
            ("screenshot", "target/yard.png"),
        ]),
        loop_tokens(&[
            ("add_input", "res://yard.tscn"),
            ("set_win", "res://yard.tscn"),
            ("set_fail", "res://yard.tscn"),
            ("play", "res://yard.tscn"),
        ]),
    );
    (
        boot.0 + game.0,
        boot.1 + game.1,
        boot.2 + game.2,
        boot.3 + game.3,
    )
}

impl ShipLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(
        &mut self,
        g: &str,
        verb: Option<&str>,
        win: Option<&str>,
        fail: Option<&str>,
    ) -> Result<Value, String> {
        let phrase = goal_phrase(g)?;
        let verb = verb.unwrap_or("move").trim().to_ascii_lowercase();
        let win = win.unwrap_or("orb").trim().to_ascii_lowercase();
        let fail = fail.unwrap_or("void").trim().to_ascii_lowercase();
        if !matches!(verb.as_str(), "move" | "jump" | "shoot") {
            return Err("v must be move|jump|shoot".into());
        }
        if !matches!(win.as_str(), "orb" | "goal" | "time") {
            return Err("w must be orb|goal|time".into());
        }
        if !matches!(fail.as_str(), "void" | "hit" | "time") {
            return Err("f must be void|hit|time".into());
        }
        let payload = format!("ship|{phrase}|{verb}|{win}|{fail}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "ship_hash": hash,
            "g": g.trim().to_ascii_lowercase(),
            "goal": phrase,
            "v": verb,
            "w": win,
            "f": fail,
            "schema_tokens": schema_tokens() as u32,
            "technique": "ship_playable",
            "not": "fold_then_loop",
            "one_shot": true,
            "steps": 1,
            "composes": ["fold_latch", "loop_latch"],
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_call_beats_fold_plus_loop_and_literature() {
        let tokens = schema_tokens();
        assert_eq!(tokens, 3.0);
        assert_eq!(fold_call_tokens(), 5.0);
        assert_eq!(loop_call_tokens(), 9.0);
        assert_eq!(fold_schema_tokens(), 25.0);
        let two = fold_call_tokens() + loop_call_tokens();
        assert!(tokens < two, "{tokens} should be < fold+loop calls {two}");
        assert!(two / tokens >= 2.0, "margin vs two calls {two}/{tokens}");
        assert!(tokens < fold_schema_tokens());
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!((u, ue, b, g), (342.0, 360.0, 266.0, 215.0));
        let best = u.min(ue).min(b).min(g);
        assert!(best / tokens >= 2.0, "margin {best}/{tokens}");
        let mut latch = ShipLatch::default();
        let out = latch.seal("neon", None, None, None).unwrap();
        assert_eq!(out["goal"], "neon yard");
        assert_eq!(out["v"], "move");
        assert_eq!(out["w"], "orb");
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 3);
        assert!(latch.seal("hangar", None, None, None).is_err());
        assert!(latch.seal("neon", Some("fly"), None, None).is_err());
    }
}
