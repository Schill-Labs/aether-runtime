//! Speculative Intent Probe + token-budget observe.
//!
//! Novel agent-first opcodes — not ports of Unreal/Unity/Bevy systems.
//! See project store `docs/inventions.md`.

use crate::hash::world_hash;
use crate::world::{Entity, World};
use crate::PlanStep;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Rough LLM token estimate without tiktoken: ceil(json_chars / 4).
pub fn estimate_tokens(v: &Value) -> u32 {
    let s = serde_json::to_string(v).unwrap_or_default();
    (s.len() as u32).div_ceil(4)
}

fn round3(n: f32) -> f32 {
    (n * 1000.0).round() / 1000.0
}

fn digest_row(e: &Entity) -> Value {
    json!([e.id, e.name, round3(e.x), round3(e.z)])
}

fn dist2(e: &Entity, world: &World) -> f32 {
    let dx = e.x - world.camera.x;
    let dz = e.z - world.camera.z;
    dx * dx + dz * dz
}

/// Auto-prune schema-min digest to fit an LLM token budget (near-camera first).
/// Shape aligns with `observe({digest:true})`: short keys + packed rows + coupled `h`.
pub fn budget_observe(
    world: &World,
    materials: &BTreeMap<i32, String>,
    elapsed: f32,
    fps: f32,
    budget_tokens: u32,
    tag: Option<&str>,
) -> Value {
    let budget = budget_tokens.max(32);
    let (hash, _) = world_hash(world, materials);

    let mut ents: Vec<&Entity> = if let Some(t) = tag {
        world.tagged(t).collect()
    } else {
        world.values().collect()
    };
    ents.sort_by(|a, b| {
        dist2(a, world)
            .partial_cmp(&dist2(b, world))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.id.cmp(&b.id))
    });

    let mut lo = 0usize;
    let mut hi = ents.len();
    let mut best = json!({
        "v": 1,
        "t": round3(elapsed),
        "f": fps,
        "n": world.size(),
        "s": world.scene,
        "m": world.mood,
        "h": hash,
        "budget": budget,
        "tokens_est": 0,
        "kept": 0,
        "pruned": ents.len(),
        "truncated": true,
        "e": [],
    });

    while lo <= hi {
        let mid = (lo + hi) / 2;
        let rows: Vec<Value> = ents.iter().take(mid).map(|e| digest_row(e)).collect();
        let mut candidate = json!({
            "v": 1,
            "t": round3(elapsed),
            "f": fps,
            "n": world.size(),
            "s": world.scene,
            "m": world.mood,
            "h": hash,
            "budget": budget,
            "tokens_est": 0,
            "kept": mid,
            "pruned": ents.len().saturating_sub(mid),
            "truncated": mid < ents.len(),
            "e": rows,
        });
        let tokens = estimate_tokens(&candidate);
        candidate["tokens_est"] = json!(tokens);
        if tokens <= budget {
            best = candidate;
            lo = mid + 1;
        } else if mid == 0 {
            let mut skeleton = json!({
                "v": 1,
                "t": round3(elapsed),
                "n": world.size(),
                "s": world.scene,
                "h": hash,
                "budget": budget,
                "tokens_est": 0,
                "kept": 0,
                "pruned": ents.len(),
                "truncated": true,
                "e": [],
            });
            let tokens = estimate_tokens(&skeleton);
            skeleton["tokens_est"] = json!(tokens);
            best = skeleton;
            break;
        } else {
            hi = mid - 1;
        }
    }

    let mut bare = best.clone();
    bare["tokens_est"] = json!(0);
    best["tokens_est"] = json!(estimate_tokens(&bare));
    best
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeBranch {
    pub id: String,
    #[serde(default)]
    pub steps: Vec<PlanStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeArgs {
    pub branches: Vec<ProbeBranch>,
    #[serde(default = "default_budget")]
    pub token_budget: u32,
    /// Branch id to leave committed; omit = rollback all (pure probe).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// If set with `commit`, only commit when winner hash matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_hash: Option<String>,
}

fn default_budget() -> u32 {
    512
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SealArgs {
    #[serde(default)]
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<PlanStep>>,
    #[serde(default = "default_budget")]
    pub token_budget: u32,
    /// `keep` (default) or `rollback` after seal digest / hash mismatch.
    #[serde(default = "default_keep")]
    pub on_fail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_hash: Option<String>,
}

fn default_keep() -> String {
    "keep".into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::World;

    #[test]
    fn budget_observe_respects_token_cap() {
        let mut w = World::new();
        for i in 0..200 {
            w.spawn(
                format!("orb_{i}"),
                std::iter::empty::<String>(),
                i as f32,
                0.0,
                i as f32 * 0.5,
                0.0,
                1.0,
            );
        }
        let mats = BTreeMap::new();
        let tight = budget_observe(&w, &mats, 0.0, 60.0, 128, None);
        let tokens = tight["tokens_est"].as_u64().unwrap();
        assert!(tokens <= 128, "tokens={tokens}");
        assert!(tight["pruned"].as_u64().unwrap() > 0);

        let loose = budget_observe(&w, &mats, 0.0, 60.0, 8_000, None);
        assert_eq!(loose["kept"].as_u64().unwrap(), 200);
        assert_eq!(loose["pruned"].as_u64().unwrap(), 0);
        assert!(loose["tokens_est"].as_u64().unwrap() <= 8_000);
    }

    #[test]
    fn estimate_tokens_scales_with_payload() {
        let small = estimate_tokens(&json!({"a": 1}));
        let big = estimate_tokens(&json!({"a": "x".repeat(400)}));
        assert!(big > small);
    }
}
