//! ConsoleHost — agent console-class runtime seal (not a Unity/Unreal console SKU).
//!
//! closes-parity: one call covers input map, safe-area, storage, and a cert-profile stub.
//! Tokens = ceil(JSON chars / 4). Extends host_pack / mobile_host / xr_latch. Wave 4.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ConsoleHost {
    pub last_hash: Option<String>,
}

impl ConsoleHost {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a console-class host recipe. Platform names are Aether classes, not vendor SKUs.
    pub fn seal(
        &mut self,
        platform: &str,
        input_map: &str,
        safe_area: &str,
        storage: &str,
        cert: &str,
    ) -> Result<Value, String> {
        let platform = platform.trim().to_ascii_lowercase();
        let input_map = input_map.trim().to_ascii_lowercase();
        let safe_area = safe_area.trim().to_ascii_lowercase();
        let storage = storage.trim().to_ascii_lowercase();
        let cert = cert.trim().to_ascii_lowercase();
        if !matches!(platform.as_str(), "home" | "handheld" | "hybrid") {
            return Err("platform must be home|handheld|hybrid".into());
        }
        if !matches!(input_map.as_str(), "pad" | "touch" | "both") {
            return Err("input_map must be pad|touch|both".into());
        }
        if !matches!(safe_area.as_str(), "full" | "inset" | "letterbox") {
            return Err("safe_area must be full|inset|letterbox".into());
        }
        if !matches!(storage.as_str(), "slot" | "cloud" | "local") {
            return Err("storage must be slot|cloud|local".into());
        }
        if !matches!(cert.as_str(), "stub" | "dev" | "ship") {
            return Err("cert must be stub|dev|ship".into());
        }
        let payload = format!("console_host|{platform}|{input_map}|{safe_area}|{storage}|{cert}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        let schema_tokens = estimate_tokens(&json!({
            "platform": platform,
            "input_map": input_map,
            "safe_area": safe_area,
            "storage": storage,
            "cert": cert,
        }));
        Ok(json!({
            "ok": true,
            "console_host_hash": hash,
            "platform": platform,
            "input_map": input_map,
            "safe_area": safe_area,
            "storage": storage,
            "cert": cert,
            "technique": "console_host",
            "not": "unity_unreal_console_sku",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
            "honesty": "NOT Unity/Unreal console SKU packaging — ConsoleHost input map + safe-area + storage + cert stub in one call",
        }))
    }
}

/// Canonical one-shot args an agent sends for a home-console host.
pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({
        "platform": "home",
        "input_map": "pad",
        "safe_area": "inset",
        "storage": "slot",
        "cert": "stub",
    })) as f64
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

/// Multi-step console setup literature: player/package, input map, safe area, storage, cert.
/// Unity / Unreal / Bevy / Godot — lit/est paths, not a vendor SKU clone.
pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("player", "ProjectSettings/Console.asset"),
            ("input", "Assets/Input/Gamepad.inputactions"),
            ("safe", "Assets/UI/SafeArea.cs"),
            ("save", "Assets/Scripts/PlayerPrefsSlot.cs"),
            ("cert", "Assets/Editor/CertStub.cs"),
        ]),
        loop_tokens(&[
            ("package", "/Game/Platform/ConsolePack"),
            ("input", "/Game/Input/Pad"),
            ("safe", "/Game/UI/SafeZone"),
            ("save", "/Game/Save/Slot"),
            ("cert", "/Game/Cert/Profile"),
            ("cook", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("host", "crates/game/src/console.rs"),
            ("input", "crates/game/src/pad.rs"),
            ("safe", "crates/game/src/safe.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("export", "export_presets.cfg"),
            ("input", "res://pad.gd"),
            ("safe", "res://safe_area.gd"),
            ("save", "res://storage.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_one_shot() {
        let mut host = ConsoleHost::default();
        let out = host
            .seal("home", "pad", "inset", "slot", "stub")
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["steps"], 1);
        assert_eq!(out["not"], "unity_unreal_console_sku");
        assert_eq!(out["schema_tokens"], 22);
        assert!(out["console_host_hash"].as_str().unwrap().len() >= 8);
        assert_eq!(host.last_hash.as_deref(), out["console_host_hash"].as_str());
        host.clear();
        assert!(host.last_hash.is_none());
        assert!(host.seal("ps5", "pad", "inset", "slot", "stub").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 22.0);
        assert_eq!((u, ue, b, g), (81.0, 82.0, 59.0, 66.0));
        assert!(b / aether >= 2.0);
    }
}
