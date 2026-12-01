//! OutSeal — ShipLatch path, then publish, then an observe seal.
//! One call `{"g":"neon"}`. The reply is only `{h,n}`.
//! Round-trip tokens = call + reply. Not `ship_playable` (#323), not
//! `compose_seal` / `play_seal` (#336). Those keep their own axes.
//!
//! Tokens = ceil(JSON chars / 4). The three-call baseline is ShipLatch's
//! reply plus a publish call/reply plus an observe call/reply. Engine
//! baselines are boot/publish step replies plus one observe dump.

use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub fn call_args() -> Value {
    json!({"g": "neon"})
}

pub fn seal_reply(hash: &str, n: usize) -> Value {
    json!({"h": hash, "n": n})
}

pub fn call_tokens() -> f64 {
    estimate_tokens(&call_args()) as f64
}

pub fn reply_tokens() -> f64 {
    estimate_tokens(&seal_reply("00000000", 12)) as f64
}

pub fn round_tokens() -> f64 {
    call_tokens() + reply_tokens()
}

fn ship_reply_tokens() -> f64 {
    estimate_tokens(&json!({
        "ok": true,
        "ship_hash": "00000000",
        "g": "neon",
        "goal": "neon yard",
        "v": "move",
        "w": "orb",
        "f": "void",
        "schema_tokens": 3,
        "technique": "ship_playable",
        "not": "fold_then_loop",
        "one_shot": true,
        "steps": 1,
        "composes": ["fold_latch", "loop_latch"],
        "player_id": 1,
        "goal_id": 2,
        "won": true,
        "playable": true,
        "world_hash": "00000000",
        "entity_count": 12
    })) as f64
}

fn publish_call_tokens() -> f64 {
    estimate_tokens(&json!({"radius": 40})) as f64
}

fn publish_reply_tokens() -> f64 {
    estimate_tokens(&json!({
        "published": 12,
        "radius": 40.0,
        "seq": 1,
        "upserts": 12,
        "removes": 0,
        "delta_bytes": 400,
        "snapshot_bytes": 800,
        "transport": "in_process",
        "protocol": "cal"
    })) as f64
}

fn observe_call_tokens() -> f64 {
    estimate_tokens(&json!({"digest": true, "limit": 12})) as f64
}

fn observe_reply_tokens() -> f64 {
    estimate_tokens(&json!({"h": "00000000", "n": 12, "rows": [[1, "orb", 0.0, 1.0]]})) as f64
}

/// ShipLatch reply + publish call/reply + observe call/reply.
pub fn three_call_tokens() -> f64 {
    call_tokens()
        + ship_reply_tokens()
        + publish_call_tokens()
        + publish_reply_tokens()
        + observe_call_tokens()
        + observe_reply_tokens()
}

fn step_reply_tokens() -> f64 {
    estimate_tokens(&json!({"ok": true, "tool": "load_scene"})) as f64
}

/// Unity 8 / Unreal 9 / Bevy 7 / Godot 6 boot-publish replies, plus one observe dump.
pub fn literature_round_baselines() -> (f64, f64, f64, f64) {
    let step = step_reply_tokens();
    let obs = observe_reply_tokens();
    (8.0 * step + obs, 9.0 * step + obs, 7.0 * step + obs, 6.0 * step + obs)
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

pub fn loop_kind(verb: Option<&str>, win: Option<&str>, fail: Option<&str>) -> Result<(String, String, String), String> {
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
    Ok((verb, win, fail))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_beats_three_calls_and_literature() {
        assert_eq!(call_tokens(), 3.0);
        assert_eq!(reply_tokens(), 6.0);
        assert_eq!(round_tokens(), 9.0);
        assert_eq!(three_call_tokens(), 145.0);
        assert!(three_call_tokens() / round_tokens() >= 2.0);
        let (u, ue, b, g) = literature_round_baselines();
        assert_eq!((u, ue, b, g), (77.0, 85.0, 69.0, 61.0));
        let best = u.min(ue).min(b).min(g);
        assert!(best / round_tokens() >= 2.0, "margin {best}");
        assert_eq!(goal_phrase("neon").unwrap(), "neon yard");
        assert!(goal_phrase("hangar").is_err());
        assert!(loop_kind(Some("fly"), None, None).is_err());
    }
}
