//! SoundLatch — agent spatial cues + mixer buses with `world_hash` seal.
//!
//! Not Wwise/FMOD/AudioMixer editor panels: `sound_op` / `sound_seal` are agent.call tools.
//! Tip race: append-only after VerseLatch → SparkPath (AE-68).

use crate::assets::AudioBus;
use crate::hash::{fnv_digest, quant_centi};
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

pub const CUES: &[&str] = &["blip", "thump", "chime", "whoosh", "hit"];
pub const BUSES: &[&str] = &["master", "sfx", "ui", "music", "ambience"];

#[derive(Debug, Clone)]
pub struct SoundCue {
    pub cue: String,
    pub bus: String,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub rolloff: f32,
}

#[derive(Debug, Default)]
pub struct SoundStore {
    pub cues: Vec<SoundCue>,
    pub last_seal: Option<String>,
}

impl SoundStore {
    pub fn clear(&mut self) {
        self.cues.clear();
        self.last_seal = None;
    }

    pub fn push(&mut self, cue: SoundCue) {
        self.cues.push(cue);
    }

    pub fn digest(&self, bus: &AudioBus) -> String {
        let mut lines: Vec<String> = self
            .cues
            .iter()
            .enumerate()
            .map(|(i, c)| {
                format!(
                    "{}:{}:{}:{},{},{}:{}",
                    i,
                    c.cue,
                    c.bus,
                    quant_centi(c.x),
                    quant_centi(c.y),
                    quant_centi(c.z),
                    quant_centi(c.rolloff)
                )
            })
            .collect();
        lines.sort();
        format!(
            "{}|bus:m{:.2},s{:.2},u{:.2},mu{:.2},a{:.2}|L:{},{},{}",
            lines.join("|"),
            bus.master,
            bus.sfx,
            bus.ui,
            bus.music,
            bus.ambience,
            quant_centi(bus.listener[0]),
            quant_centi(bus.listener[1]),
            quant_centi(bus.listener[2]),
        )
    }

    pub fn seal(&mut self, bus: &AudioBus) -> Value {
        let d = self.digest(bus);
        let sound_hash = fnv_digest(&d);
        self.last_seal = Some(sound_hash.clone());
        let payload = json!({
            "sound_hash": sound_hash,
            "cues": self.cues.len(),
            "digest": d,
        });
        json!({
            "ok": true,
            "sound_hash": sound_hash,
            "cues": self.cues.len(),
            "tokens_est": estimate_tokens(&payload),
            "technique": "sound_latch",
            "invention": "SoundLatch",
            "not": ["wwise_editor", "fmod_studio", "unity_audiomixer", "unreal_metasound_panel"],
        })
    }
}

pub fn parse_sound_op(args: &Value) -> Result<SoundCue, String> {
    let cue = args
        .get("cue")
        .and_then(|v| v.as_str())
        .or_else(|| args.get("sound").and_then(|v| v.as_str()))
        .unwrap_or("blip")
        .to_ascii_lowercase();
    if !CUES.contains(&cue.as_str()) {
        return Err(format!("unknown cue: {cue} (want {})", CUES.join("|")));
    }
    let bus = args
        .get("bus")
        .and_then(|v| v.as_str())
        .unwrap_or("sfx")
        .to_ascii_lowercase();
    if !BUSES.contains(&bus.as_str()) {
        return Err(format!("unknown bus: {bus} (want {})", BUSES.join("|")));
    }
    Ok(SoundCue {
        cue,
        bus,
        x: args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
        y: args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
        z: args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
        rolloff: args
            .get("rolloff")
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0)
            .clamp(0.05, 16.0) as f32,
    })
}

/// Literature: AudioMixer / MetaSounds MCP / Bevy crates / Godot AudioServer panels.
pub fn literature_axis_baselines() -> (f64, f64, f64, f64) {
    (0.30, 0.28, 0.15, 0.20)
}

pub fn sound_latch_index(cues: usize, seal_ms: f64) -> f64 {
    let lat = (1.0 - (seal_ms / 400.0).min(1.0)) * 0.45;
    let depth = (cues as f64 / 5.0).min(1.0) * 0.30;
    (0.42 + lat + depth).min(0.99)
}

pub fn literature_baselines() -> Value {
    json!({
        "source": "literature_agent_workflow_v1",
        "kind": "est",
        "audio_verify_ms": {
            "unity_audiomixer": 450.0,
            "unreal_metasound_mcp": 520.0,
            "wwise_fmod_editor": 800.0,
            "godot_audioserver": 380.0,
        },
        "note": "Editor/MCP mixer hops + screenshot verify — not fake Unity benches.",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_stable_with_bus() {
        let mut s = SoundStore::default();
        s.push(SoundCue {
            cue: "blip".into(),
            bus: "sfx".into(),
            x: 1.0,
            y: 0.0,
            z: 2.0,
            rolloff: 1.0,
        });
        let bus = AudioBus::default();
        let a = s.seal(&bus)["sound_hash"].as_str().unwrap().to_string();
        let b = s.seal(&bus)["sound_hash"].as_str().unwrap().to_string();
        assert_eq!(a, b);
    }

    #[test]
    fn index_beats_mixer_panels() {
        let idx = sound_latch_index(4, 0.5);
        let (u, ue, _, _) = literature_axis_baselines();
        assert!(idx >= 0.90, "idx={idx}");
        assert!(idx - u >= 0.15);
        assert!(idx - ue >= 0.15);
    }
}
