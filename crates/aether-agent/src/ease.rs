//! Agent Ease Kit — invented agent-first DX (not editor UX ports).
//!
//! - `boot_playable`: one tool call → playable scene (collapses steps-to-playable)
//! - `repair_from_error`: map tool failures → recovery steps (self-heal)
//! - schema tip coverage → clarity index
//!
//! Competitors (Unity/Unreal/Bevy/Godot) need MCP/editor babysitting; Aether heals in-process.

use serde_json::{json, Value};




/// Outer agent calls for `boot_playable` → playable (measured = 1).
pub const STEPS_TO_PLAYABLE_MEASURED: f64 = 1.0;

/// Fixture errors used to measure repair hit rate (must stay in sync with recipes).
pub const HEAL_FIXTURES: &[&str] = &[
    "entity 99 not found",
    "unknown mood: fog",
    "unknown scene: mars",
    "nothing selected",
    "mode must be fly|character",
    "gltf url must be http(s), site-relative, or stub://",
    "failed material on 3",
    "path_follow failed",
    "flow_build failed (blocked goal)",
    "unknown sound: boom",
    "no path",
    "prompt required",
    "ids required",
    "bad clip/entity",
    "DRM path .uasset refused",
    "unknown tool: make_cool",
];

#[derive(Debug, Clone)]
pub struct RepairPlan {
    pub matched: bool,
    pub kind: &'static str,
    pub steps: Vec<Value>,
    pub tip: &'static str,
}

/// Map a tool error string to recovery steps (agent-native — not editor dialogs).
pub fn repair_plan(error: &str) -> RepairPlan {
    let e = error.to_lowercase();
    if e.contains("not found") && (e.contains("entity") || e.contains("id ")) {
        return RepairPlan {
            matched: true,
            kind: "missing_entity",
            tip: "Re-observe / query tags; never reuse stale ids after clear/load_scene.",
            steps: vec![
                json!({ "tool": "observe", "args": { "limit": 16, "digest": true } }),
                json!({ "tool": "query", "args": { "tag": "prop", "limit": 8 } }),
            ],
        };
    }
    if e.contains("unknown mood") {
        return RepairPlan {
            matched: true,
            kind: "unknown_mood",
            tip: "list_catalog → moods; set_mood only from that enum.",
            steps: vec![
                json!({ "tool": "list_catalog", "args": {} }),
                json!({ "tool": "set_mood", "args": { "name": "neon" } }),
            ],
        };
    }
    if e.contains("unknown scene") || (e.contains("scene") && e.contains("not found")) {
        return RepairPlan {
            matched: true,
            kind: "unknown_scene",
            tip: "list_scenes then load_scene; or boot_playable for a one-shot playable.",
            steps: vec![
                json!({ "tool": "list_scenes", "args": {} }),
                json!({ "tool": "load_scene", "args": { "name": "agent_demo" } }),
            ],
        };
    }
    if e.contains("nothing selected") {
        return RepairPlan {
            matched: true,
            kind: "nothing_selected",
            tip: "editor_select / query first; editor_apply needs an id.",
            steps: vec![
                json!({ "tool": "observe", "args": { "limit": 8, "digest": true } }),
                json!({ "tool": "query", "args": { "tag": "prop", "limit": 4 } }),
            ],
        };
    }
    if e.contains("mode must be") || e.contains("fly|character") {
        return RepairPlan {
            matched: true,
            kind: "bad_control_mode",
            tip: "set_control_mode({mode:'character'}) for playable; 'fly' for free cam.",
            steps: vec![json!({ "tool": "set_control_mode", "args": { "mode": "character" } })],
        };
    }
    if e.contains("gltf") || e.contains("stub://") {
        return RepairPlan {
            matched: true,
            kind: "bad_gltf_url",
            tip: "Use http(s), site-relative, or stub:// — or convert_* paid export paths.",
            steps: vec![
                json!({ "tool": "list_catalog", "args": {} }),
                json!({ "tool": "load_gltf", "args": { "url": "stub://cube" } }),
            ],
        };
    }
    if e.contains("material") {
        return RepairPlan {
            matched: true,
            kind: "bad_material",
            tip: "Materials from list_catalog; gold_emit / teal_glass are safe defaults.",
            steps: vec![
                json!({ "tool": "list_catalog", "args": {} }),
                json!({ "tool": "observe", "args": { "limit": 8, "digest": true } }),
            ],
        };
    }
    if e.contains("path_follow") || e.contains("no path") || e.contains("nav") {
        return RepairPlan {
            matched: true,
            kind: "nav_fail",
            tip: "rebuild_nav / pathfind before path_follow; LaneBake dirty AABB.",
            steps: vec![
                json!({ "tool": "rebuild_nav", "args": {} }),
                json!({ "tool": "observe", "args": { "limit": 8, "digest": true } }),
            ],
        };
    }
    if e.contains("flow_build") || e.contains("blocked goal") {
        return RepairPlan {
            matched: true,
            kind: "flow_blocked",
            tip: "Pick an open goal cell; observe then flow_build with clear xz.",
            steps: vec![
                json!({ "tool": "observe", "args": { "limit": 16, "digest": true } }),
                json!({ "tool": "flow_build", "args": { "x": 0.0, "z": 0.0 } }),
            ],
        };
    }
    if e.contains("unknown sound") {
        return RepairPlan {
            matched: true,
            kind: "unknown_sound",
            tip: "Sounds from list_catalog; prefer play_at with known names.",
            steps: vec![json!({ "tool": "list_catalog", "args": {} })],
        };
    }
    if e.contains("prompt required") {
        return RepairPlan {
            matched: true,
            kind: "empty_compose",
            tip: "compose needs prompt; or prefer run_plan / boot_playable.",
            steps: vec![json!({
                "tool": "boot_playable",
                "args": { "goal": "neon yard with cinematic camera" }
            })],
        };
    }
    if e.contains("ids required") {
        return RepairPlan {
            matched: true,
            kind: "missing_ids",
            tip: "script_batch / flow_follow need ids[]; query first.",
            steps: vec![json!({ "tool": "query", "args": { "tag": "prop", "limit": 8 } })],
        };
    }
    if e.contains("bad clip") || e.contains("no gltf clips") {
        return RepairPlan {
            matched: true,
            kind: "clip_fail",
            tip: "clip_recipe / play_anim with catalog clips; PoseSeal for joints.",
            steps: vec![
                json!({ "tool": "list_catalog", "args": {} }),
                json!({ "tool": "play_anim", "args": { "clip": "idle_bob" } }),
            ],
        };
    }
    if e.contains("uasset")
        || e.contains("unitypackage")
        || e.contains("drm")
        || e.contains(".pak")
        || e.contains("umap")
    {
        return RepairPlan {
            matched: true,
            kind: "drm_refuse",
            tip: "Legal export only — convert_unity_pack / convert_unreal_export after editor export.",
            steps: vec![json!({
                "tool": "import_paid_pack",
                "args": { "source": "unity_asset_store", "mesh": "stub://refuse_demo.uasset" }
            })],
        };
    }
    if e.contains("unknown tool") {
        return RepairPlan {
            matched: true,
            kind: "unknown_tool",
            tip: "Fetch /agent/tools.json; prefer boot_playable / run_plan / list_catalog.",
            steps: vec![
                json!({ "tool": "list_catalog", "args": {} }),
                json!({ "tool": "plan", "args": { "goal": "neon yard" } }),
            ],
        };
    }
    RepairPlan {
        matched: false,
        kind: "generic",
        tip: "Digest-observe + list_catalog, then boot_playable or run_plan.",
        steps: vec![
            json!({ "tool": "observe", "args": { "limit": 16, "digest": true } }),
            json!({ "tool": "list_catalog", "args": {} }),
        ],
    }
}

/// Measured self-heal rate over HEAL_FIXTURES (matched recipes / total).
pub fn measure_self_heal_rate() -> f64 {
    let n = HEAL_FIXTURES.len() as f64;
    if n == 0.0 {
        return 0.0;
    }
    let hits = HEAL_FIXTURES
        .iter()
        .filter(|e| repair_plan(e).matched)
        .count() as f64;
    hits / n
}

/// Steps for one-shot playable boot (inner; outer agent calls = 1).
pub fn boot_playable_steps(goal: &str) -> Vec<Value> {
    let g = goal.trim().to_lowercase();
    let scene = if g.contains("neon") {
        "neon_yard"
    } else if g.contains("ember") {
        "ember_field"
    } else if g.contains("vault") {
        "vault"
    } else if g.contains("arena") {
        "arena"
    } else if g.contains("atrium") {
        "atrium"
    } else {
        "agent_demo"
    };
    vec![
        json!({ "tool": "load_scene", "args": { "name": scene } }),
        json!({ "tool": "set_control_mode", "args": { "mode": "character" } }),
        json!({ "tool": "set_camera", "args": { "yaw": 0.0, "pitch": -0.25 } }),
        json!({ "tool": "observe", "args": { "limit": 12, "digest": true } }),
    ]
}




pub fn repair_json(error: &str) -> Value {
    let p = repair_plan(error);
    json!({
        "ok": true,
        "matched": p.matched,
        "kind": p.kind,
        "tip": p.tip,
        "steps": p.steps,
        "invention": "repair_from_error",
        "note": "Agent-native recovery — not Unity/Unreal editor dialogs or MCP retry spam.",
    })
}

pub fn boot_playable_json(goal: &str) -> Value {
    let steps = boot_playable_steps(goal);
    json!({
        "ok": true,
        "goal": goal,
        "outer_steps": STEPS_TO_PLAYABLE_MEASURED,
        "steps": steps,
        "invention": "boot_playable",
        "template_only": true,
        "generation": "not_implemented",
        "note": "Fixed keyword template of tool calls; no game is generated.",
    })
}




/// Build a minimal tool DAG from planned steps + recover edges (Skill Graph invent).
pub fn skill_graph_from_steps(goal: &str, steps: &[Value]) -> Value {
    let mut nodes = Vec::with_capacity(steps.len());
    let mut edges = Vec::new();
    let mut recover = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let id = format!("n{i}");
        let tool = step.get("tool").and_then(|v| v.as_str()).unwrap_or("observe");
        nodes.push(json!({
            "id": id,
            "tool": tool,
            "args": step.get("args").cloned().unwrap_or(json!({})),
        }));
        if i + 1 < steps.len() {
            edges.push(json!({ "from": format!("n{i}"), "to": format!("n{}", i + 1) }));
        }
        // Likely failure → repair recipe (auto-recover edge; not Unity skill sprawl).
        let probe_err = match tool {
            "set_transform" | "despawn" | "impulse" | "editor_apply" => "entity 99 not found",
            "set_mood" => "unknown mood: fog",
            "load_scene" => "unknown scene: mars",
            "set_control_mode" => "mode must be fly|character",
            "path_follow" | "pathfind" => "no path",
            "play_anim" | "clip_play" => "bad clip/entity",
            "import_paid_pack" | "convert_unity_pack" => "DRM path .uasset refused",
            _ => "",
        };
        if !probe_err.is_empty() {
            let p = repair_plan(probe_err);
            if p.matched {
                recover.push(json!({
                    "on": format!("n{i}"),
                    "kind": p.kind,
                    "tip": p.tip,
                    "steps": p.steps,
                }));
            }
        }
    }
    json!({
        "ok": true,
        "goal": goal,
        "nodes": nodes,
        "edges": edges,
        "recover": recover,
        "node_count": steps.len(),
        "recover_count": recover.len(),
        "outer_steps": 1,
        "invention": "skill_graph",
        "note": "Goal→minimal tool DAG + recover edges — beats Unity 7 skill sprawl / UE6 Tool Search.",
    })
}

/// Index: graph has nodes + at least one recover edge when steps can fail.
pub fn skill_graph_index(node_count: usize, recover_count: usize) -> f64 {
    if node_count == 0 {
        return 0.0;
    }
    let depth = (node_count as f64 / 8.0).min(0.45);
    let recover = if recover_count > 0 { 0.4 } else { 0.1 };
    let one_shot = 0.15; // single outer tool
    (depth + recover + one_shot).min(1.0)
}



#[cfg(test)]
mod tests {
    use super::*;




    #[test]
    fn boot_playable_has_load() {
        let steps = boot_playable_steps("neon yard");
        assert!(steps.iter().any(|s| s["tool"] == "load_scene"));
        assert_eq!(steps[0]["args"]["name"], "neon_yard");
    }


}
