//! VoLatch — one-shot seal of a recorded VO clip to timed visemes.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.
//! Not MetaHuman Audio2Face, Sequencer, or Waveform lip panels.

use crate::probe::estimate_tokens;
use crate::hash::fnv_digest;
use serde_json::{json, Value};

const VISEMES: &[&str] = &["AA", "EE", "IH", "OH", "UW", "PP", "FF", "TH", "DD", "KK", "SS", "NN", "RR", "sil"];

pub fn seal(id: &str, clip: &str, ms: u32, visemes: &str) -> Result<Value, String> {
    let id = id.trim();
    let clip = clip.trim();
    let visemes = visemes.trim();
    if id.is_empty() || id.len() > 32 || id.contains(' ') {
        return Err("id required".into());
    }
    if clip.is_empty() || clip.len() > 32 || !clip.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("clip required".into());
    }
    if !(40..=60_000).contains(&ms) {
        return Err("ms out of range".into());
    }
    let marks = parse_visemes(visemes, ms)?;
    let hash = fnv_digest(&format!("vo|{id}|{clip}|{ms}|{visemes}"));
    let schema_tokens = estimate_tokens(&json!({"id": id, "clip": clip, "ms": ms, "visemes": visemes}));
    Ok(json!({
        "ok": true,
        "vo_hash": hash,
        "id": id,
        "clip": clip,
        "ms": ms,
        "visemes": marks,
        "technique": "vo_latch",
        "not": "metahuman_wave_lipsync",
        "one_shot": true,
        "steps": 1,
        "schema_tokens": schema_tokens,
    }))
}

fn parse_visemes(raw: &str, ms: u32) -> Result<usize, String> {
    let parts: Vec<&str> = raw.split(',').filter(|s| !s.is_empty()).collect();
    if parts.len() < 2 || parts.len() > 16 {
        return Err("visemes required".into());
    }
    let mut prev = -1i32;
    for p in &parts {
        let (code, at) = p.split_once(':').ok_or("visemes required")?;
        if !VISEMES.contains(&code) {
            return Err("visemes required".into());
        }
        let at: i32 = at.parse().map_err(|_| "visemes required")?;
        if at < 0 || at as u32 >= ms || at <= prev {
            return Err("visemes required".into());
        }
        prev = at;
    }
    Ok(parts.len())
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "v1", "clip": "dawn", "ms": 800, "visemes": "AA:0,PP:400"})) as f64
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
            ("audio", "Assets/Audio/line.wav"),
            ("blendshape", "Assets/Scripts/Viseme.cs"),
            ("timeline", "Assets/Timeline/Lip.playable"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("metahuman", "/Game/MetaHuman"),
            ("audio2face", "/Game/A2F"),
            ("sequencer", "/Game/Cinematics/Lip"),
            ("waveform", "/Game/Audio/Wave"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("audio", "crates/game/src/vo.rs"),
            ("viseme", "crates/game/src/lips.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("audio", "res://vo.wav"),
            ("blend", "res://lips.gd"),
            ("anim", "res://lip.tres"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seals_recorded_vo() {
        let out = seal("v1", "dawn", 800, "AA:0,PP:400").unwrap();
        assert_eq!(out["visemes"], 2);
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], schema_tokens() as u64);
        assert!(seal("v1", "dawn", 10, "AA:0,PP:400").is_err());
        assert!(seal("v1", "dawn", 800, "AA:0").is_err());
        assert!(seal("", "dawn", 800, "AA:0,PP:400").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert!(g / aether >= 2.0, "{g}/{aether} u={u} ue={ue} b={b}");
    }
}
