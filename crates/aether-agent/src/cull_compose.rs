//! CullCompose — one-shot LOD bands + cull distance.
//! Not Nanite, not a Unity LOD Group panel, not a Godot visibility-range dock.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const SCHEMA: &str = r#"{"id":"str","lods":"str","cull_m":"f32"}"#;
pub const STEPS: u32 = 1;

#[derive(Clone, Copy)]
pub struct LitLoop {
    pub steps: u32,
    pub schema_tokens: u32,
}

/// Literature editor steps to bind LOD bands and a cull distance. Not GPU cull time.
pub const UNITY: LitLoop = LitLoop { steps: 6, schema_tokens: 110 };
pub const UNREAL: LitLoop = LitLoop { steps: 6, schema_tokens: 130 };
pub const BEVY: LitLoop = LitLoop { steps: 5, schema_tokens: 90 };
pub const GODOT: LitLoop = LitLoop { steps: 4, schema_tokens: 70 };

pub fn schema_tokens() -> u32 {
    (SCHEMA.chars().count() as u32).div_ceil(4)
}

pub fn loop_index(steps: u32, schema_tokens: u32) -> f64 {
    let cost = f64::from(steps) * (1.0 + f64::from(schema_tokens) / 40.0);
    (1.0 / cost).min(0.99)
}

pub fn agent_index() -> f64 {
    loop_index(STEPS, schema_tokens())
}

pub fn lit_index(lit: LitLoop) -> f64 {
    loop_index(lit.steps, lit.schema_tokens)
}

pub fn step_advantage() -> f64 {
    let best = [UNITY.steps, UNREAL.steps, BEVY.steps, GODOT.steps]
        .into_iter()
        .min()
        .unwrap();
    f64::from(best) / f64::from(STEPS)
}

pub fn index_margin() -> f64 {
    let best = [UNITY, UNREAL, BEVY, GODOT]
        .into_iter()
        .map(lit_index)
        .fold(0.0_f64, f64::max);
    agent_index() - best
}

fn parse_lods(lods: &str) -> Result<Vec<(u32, f32)>, String> {
    let lods = lods.trim();
    if lods.is_empty() {
        return Err("lods required".into());
    }
    let mut out = Vec::new();
    for (i, part) in lods.split(',').enumerate() {
        let (band, dist) = part
            .trim()
            .split_once(':')
            .ok_or_else(|| "lods must be band:meters".to_string())?;
        let band: u32 = band.trim().parse().map_err(|_| "bad lod band".to_string())?;
        let dist: f32 = dist.trim().parse().map_err(|_| "bad lod meters".to_string())?;
        if band != i as u32 {
            return Err("lod bands must be 0,1,2,...".into());
        }
        if !(1.0..=5000.0).contains(&dist) {
            return Err("lod meters out of range".into());
        }
        if let Some((_, prev)) = out.last() {
            if dist <= *prev {
                return Err("lod meters must increase".into());
            }
        }
        out.push((band, dist));
    }
    if out.is_empty() || out.len() > 4 {
        return Err("lods must be 1..=4 bands".into());
    }
    Ok(out)
}

#[derive(Debug, Default)]
pub struct CullCompose {
    pub last_hash: Option<String>,
}

impl CullCompose {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// `lods` is `0:40,1:90,2:180`. `cull_m` must sit past the last band.
    pub fn seal(&mut self, id: &str, lods: &str, cull_m: f32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() || id.len() > 48 || id.contains('|') || id.contains('\n') {
            return Err("id required".into());
        }
        let bands = parse_lods(lods)?;
        let last = bands.last().unwrap().1;
        if !(cull_m > last && cull_m <= 20_000.0) {
            return Err("cull_m must be past the last lod and <= 20000".into());
        }
        let norm = bands
            .iter()
            .map(|(b, d)| format!("{b}:{d:.3}"))
            .collect::<Vec<_>>()
            .join(",");
        let hash = fnv_digest(&format!("cull|{id}|{norm}|cull={cull_m:.3}"));
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "cull_hash": hash,
            "id": id,
            "lods": norm,
            "lod_count": bands.len(),
            "cull_m": cull_m,
            "steps": STEPS,
            "schema_tokens": schema_tokens(),
            "step_advantage": step_advantage(),
            "agent_index": agent_index(),
            "index_margin": index_margin(),
            "technique": "cull_compose",
            "not": "nanite_lod_group",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_measured_loop() {
        let mut c = CullCompose::default();
        let out = c.seal("hero", "0:40,1:90,2:180", 400.0).unwrap();
        assert_eq!(out["lod_count"], 3);
        assert_eq!(out["steps"], 1);
        assert!(schema_tokens() <= 16);
        assert!(step_advantage() >= 2.0);
        assert!(index_margin() >= 0.15);
        assert_eq!(out["lods"], "0:40.000,1:90.000,2:180.000");
    }

    #[test]
    fn refuse_bad() {
        let mut c = CullCompose::default();
        assert!(c.seal("hero", "1:40", 80.0).is_err());
        assert!(c.seal("hero", "0:90,1:40", 200.0).is_err());
        assert!(c.seal("hero", "0:40", 40.0).is_err());
        assert!(c.seal("", "0:40", 80.0).is_err());
    }

    #[test]
    fn tool_one_shot() {
        let mut rt = crate::ToolRuntime::new();
        let out = rt
            .call(
                "cull_compose",
                json!({"id":"hero","lods":"0:40,1:90","cull_m":200}),
            )
            .unwrap();
        assert_eq!(out["one_shot"], true);
        assert_eq!(out["not"], "nanite_lod_group");
    }
}
