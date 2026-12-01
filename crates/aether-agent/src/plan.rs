//! Offline planner — TS `planGoal` parity (regex intent → ordered tool steps).

use crate::catalog::list_scene_names;
use serde_json::{json, Value};

const HOT_SCENES: &[&str] = &["arena", "vault", "agent_demo"];

/// Compile a natural-language goal into ordered tool envelopes (no LLM).
pub fn plan_goal(goal: &str) -> Value {
    let g_raw = goal.trim();
    let g = g_raw.to_lowercase();
    let mut rationale: Vec<String> = Vec::new();
    let mut steps: Vec<Value> = Vec::new();
    let mut efficiency_notes: Vec<String> = Vec::new();

    if g.is_empty() {
        return json!({
            "goal": goal,
            "rationale": ["Empty goal — observe only."],
            "steps": [{ "tool": "observe", "args": { "limit": 16, "digest": true } }],
            "efficiency_notes": [
                "Always observe before mutating.",
                "digest observe (schema-min + world_hash) for token-light loops."
            ],
        });
    }

    if g.starts_with("see act") || g.starts_with("observe act") {
        return json!({
            "goal": goal,
            "rationale": ["see_act — look inside the call, then act. No digest on the wire."],
            "steps": [{ "tool": "see_act", "args": { "a": "go" } }],
            "efficiency_notes": ["One round. Reply is {w,h}, not an observe payload plus a second tool."],
        });
    }

    if g.starts_with("plan act") {
        return json!({
            "goal": goal,
            "rationale": ["plan_act — plan, run the first act, return a compact tip."],
            "steps": [{ "tool": "plan_act", "args": { "g": "neon yard" } }],
            "efficiency_notes": ["Tip is {a,ok}. The act result stays inside the call."],
        });
    }

    if g.starts_with("ship act") {
        return json!({
            "goal": goal,
            "rationale": ["ship_act — pack the playable, return the first observe as {s,n}."],
            "steps": [{ "tool": "ship_act", "args": { "g": "aaa" } }],
            "efficiency_notes": ["Card ≤10 tokens. Pack and inspect dumps stay inside the call."],
        });
    }

    if g.starts_with("build round") {
        return json!({
            "goal": goal,
            "rationale": ["build_round — compose, play, return the observe card."],
            "steps": [{ "tool": "build_round", "args": { "g": "yard" } }],
            "efficiency_notes": ["Card is {s,n}. Panel dumps stay inside the call."],
        });
    }

    if g.starts_with("play loop") {
        return json!({
            "goal": goal,
            "rationale": ["play_loop — possess, drive, win, log. Receipt is {w}."],
            "steps": [{ "tool": "play_loop", "args": { "g": "win" } }],
            "efficiency_notes": ["play_loop_tokens is schema plus receipt. Panels stay inside."],
        });
    }

    if g.starts_with("lane win") {
        return json!({
            "goal": goal,
            "rationale": ["Play to the goal and report where the player stopped."],
            "steps": [{ "tool": "lane_win", "args": { "g": "win" } }],
            "efficiency_notes": ["The {w,x} receipt contains the win bit and stopped x in tenths."],
        });
    }

    if g.starts_with("build win") {
        return json!({
            "goal": goal,
            "rationale": ["build_win — compose, possess, drive, win. Receipt is {n,w}."],
            "steps": [{ "tool": "build_win", "args": { "g": "yard" } }],
            "efficiency_notes": ["build_win_tokens is schema plus receipt. Editor panels stay inside."],
        });
    }

    steps.push(json!({ "tool": "observe", "args": { "limit": 16, "digest": true } }));
    rationale.push("Sense world before acting (digest).".into());

    // Agent Ease Kit: one-shot playable collapses outer steps_to_playable.
    if regex_any(
        &g,
        &[
            "boot playable",
            "boot_playable",
            "easy playable",
            "one-shot playable",
            "oneshot playable",
        ],
    ) || g == "playable"
    {
        steps.clear();
        steps.push(json!({ "tool": "boot_playable", "args": { "goal": goal } }));
        rationale.push("boot_playable one-shot — load + character + camera + digest.".into());
        efficiency_notes.push(
            "Outer steps_to_playable=1; prefer over MCP/PIE babysitting.".into(),
        );
        return json!({ "goal": goal, "rationale": rationale, "steps": steps, "efficiency_notes": efficiency_notes });
    }

    if regex_any(
        &g,
        &[
            "ship_playable",
            "ship playable",
            "aaa slice",
            "aaa-slice",
            "play publish",
        ],
    ) {
        steps.clear();
        steps.push(json!({ "tool": "ship_playable", "args": { "goal": goal } }));
        rationale.push("ship_playable one-shot — boot, play, publish.".into());
        efficiency_notes.push(
            "Outer steps_to_playable=1 for the full loop; schema_tokens is this payload.".into(),
        );
        return json!({ "goal": goal, "rationale": rationale, "steps": steps, "efficiency_notes": efficiency_notes });
    }

    // One outer call: scene → possess → drive → win. Inner tools stay off the transcript.
    if regex_any(
        &g,
        &[
            "orb rush",
            "playable",
            "reach the goal",
            "win the game",
            "full game",
            "agent demo play",
            "plan play",
            "possess win",
        ],
    ) {
        let scene = crate::plan_play::scene_token(&g);
        steps.clear();
        steps.push(json!({ "tool": "plan_play", "args": { "s": scene } }));
        rationale.push(
            "plan_play one-shot — scene, possess, drive, win. Outer calls = 1.".into(),
        );
        efficiency_notes.push(
            "Schema is {s}. Load, possess, sim, and check_goal stay inside the call.".into(),
        );
        return json!({ "goal": goal, "rationale": rationale, "steps": steps, "efficiency_notes": efficiency_notes });
    }

    let scenes = list_scene_names();
    let builtin_hit = scenes.iter().find(|s| {
        let spaced = s.replace('_', " ");
        g.contains(&spaced) || g.contains(*s)
    });
    let hot_hit = HOT_SCENES.iter().find(|s| g.contains(*s)).copied();

    if builtin_hit.is_some()
        || hot_hit.is_some()
        || regex_any(
            &g,
            &[
                "atrium",
                "neon yard",
                "ember field",
                "showcase",
                "demo scene",
                "agent demo",
                "arena",
                "vault",
            ],
        )
    {
        let name = hot_hit
            .or_else(|| builtin_hit.copied())
            .unwrap_or_else(|| {
                if g.contains("neon") {
                    "neon_yard"
                } else if g.contains("ember") {
                    "ember_field"
                } else if g.contains("vault") {
                    "vault"
                } else if g.contains("arena") {
                    "arena"
                } else if g.contains("agent_demo") || g.contains("agent demo") {
                    "agent_demo"
                } else {
                    "atrium"
                }
            });
        if hot_hit.is_some() || name == "arena" || name == "vault" || name == "agent_demo" {
            steps.push(json!({ "tool": "list_scenes", "args": {} }));
        }
        steps.push(json!({ "tool": "load_scene", "args": { "name": name } }));
        rationale.push(format!(
            "Packaged scene \"{name}\" is cheaper than compose-from-scratch."
        ));
        efficiency_notes.push("Prefer load_scene /scenes JSON over N× spawn.".into());
    } else if regex_any(&g, &["clear", "reset", "empty", "wipe"]) {
        // Native: skip save_world (not yet implemented); clear is enough.
        steps.push(json!({ "tool": "clear", "args": { "all": true } }));
        rationale.push("Destructive clear (native skips save_world until persistence lands).".into());
    } else if regex_any(
        &g,
        &[
            "crowd",
            "army",
            "swarm",
            "thousand",
            "field of",
            "many units",
        ],
    ) || count_3_to_5(&g).is_some()
    {
        let count = count_3_to_5(&g)
            .unwrap_or(2000)
            .clamp(200, 20_000);
        if regex_any(&g, &["neon", "cyber"]) {
            steps.push(json!({ "tool": "set_mood", "args": { "mood": "neon" } }));
        } else if regex_any(&g, &["ember", "fire", "lava"]) {
            steps.push(json!({ "tool": "set_mood", "args": { "mood": "ember" } }));
        } else if regex_any(&g, &["storm", "rain"]) {
            steps.push(json!({ "tool": "set_mood", "args": { "mood": "storm" } }));
        }
        steps.push(json!({ "tool": "burst_spawn", "args": { "count": count, "radius": 22 } }));
        rationale.push(format!("Crowd scale → burst_spawn({count}) single draw call."));
        efficiency_notes.push("Never spawn() in a loop for crowds.".into());
    } else if regex_any(&g, &["benchmark", "perf", "profile", "speed test"]) {
        steps.push(json!({ "tool": "set_quality", "args": { "tier": "fast" } }));
        steps.push(json!({ "tool": "benchmark", "args": { "instances": 5000 } }));
        steps.push(json!({ "tool": "optimize", "args": {} }));
        steps.push(json!({ "tool": "scorecard", "args": {} }));
        rationale.push("Perf path: drop quality, microbench, optimize, scorecard.".into());
    } else if regex_any(&g, &["flow field", "flow_build", "herd", "swarm to", "rally"]) {
        steps.push(json!({ "tool": "rebuild_nav", "args": {} }));
        steps.push(json!({ "tool": "flow_build", "args": { "x": 0, "z": -8 } }));
        steps.push(json!({ "tool": "query", "args": { "tag": "drone", "limit": 16 } }));
        rationale.push("Bake flow toward a rally point; bind flow_follow ids from query.".into());
        efficiency_notes.push("Flow fields beat N× pathfind for crowds.".into());
    } else if regex_any(&g, &["patrol", "guard route", "walk between"]) {
        steps.push(json!({ "tool": "rebuild_nav", "args": {} }));
        steps.push(json!({ "tool": "spawn", "args": { "kind": "drone", "x": 0, "z": 4, "tag": "drone" } }));
        steps.push(json!({
            "tool": "attach_patrol",
            "args": { "id": 1, "ax": -6, "az": 0, "bx": 6, "bz": 0, "wait": 0.25 }
        }));
        steps.push(json!({ "tool": "sim_step", "args": { "seconds": 0.5 } }));
        rationale.push("Spawn mobile + attach_patrol A↔B (path_follow legs on sim_step).".into());
        efficiency_notes.push("patrol_route for N waypoints; script_batch to decorate many ids.".into());
    } else if regex_any(&g, &["navmesh", "bake nav", "rebuild nav"]) {
        steps.push(json!({ "tool": "rebuild_nav", "args": {} }));
        steps.push(json!({
            "tool": "navmesh_path",
            "args": { "fx": -10, "fz": -10, "tx": 10, "tz": 10 }
        }));
        rationale.push("Heightfield bake then verify portal path corner-to-corner.".into());
    } else if regex_any(&g, &["path", "navigate", "walk to", "route"]) {
        steps.push(json!({ "tool": "rebuild_nav", "args": {} }));
        steps.push(json!({
            "tool": "pathfind",
            "args": { "fx": 0, "fz": 10, "tx": 0, "tz": -8 }
        }));
        rationale.push("Rebuild nav then pathfind; prefers navmesh when available.".into());
    } else if regex_any(&g, &["editor", "select", "export scene", "gizmo", "editor material"]) {
        steps.push(json!({ "tool": "undo_checkpoint", "args": { "label": "editor_loop" } }));
        steps.push(json!({ "tool": "editor_enable", "args": { "enabled": true } }));
        steps.push(json!({ "tool": "query", "args": { "tag": "prop", "limit": 8 } }));
        steps.push(json!({ "tool": "world_hash", "args": {} }));
        steps.push(json!({ "tool": "editor_export", "args": { "name": "agent_export" } }));
        rationale.push(
            "Agent editor: checkpoint → enable → query → editor_apply (bind id) → export; apply returns world_hash in one RTT.".into(),
        );
        efficiency_notes.push(
            "Prefer editor_apply({id, dx, material, export}) over multi-tool MCP/DCC script loops.".into(),
        );
    } else if regex_any(&g, &["replica", "multiplayer", "network", "delta"]) {
        steps.push(json!({ "tool": "publish_replica", "args": { "radius": 40 } }));
        steps.push(json!({
            "tool": "lockstep_tick",
            "args": { "actions": { "kind": "heartbeat" } }
        }));
        rationale.push("Interest-filtered delta + lockstep checksum tick.".into());
    } else if regex_any(&g, &["physics", "knock", "kick", "impulse", "fall"]) {
        steps.push(json!({ "tool": "query", "args": { "tag": "prop", "limit": 5 } }));
        rationale.push("Query targets, then enable_physics + impulse on chosen ids.".into());
        efficiency_notes
            .push("Plan returns query first — bind impulse ids from query results.".into());
    } else if regex_any(
        &g,
        &["verify", "checkpoint", "world hash", "world_hash", "closed loop", "closed-loop", "undo"],
    ) {
        steps.push(json!({ "tool": "undo_checkpoint", "args": { "label": "agent_verify" } }));
        steps.push(json!({ "tool": "world_hash", "args": {} }));
        rationale.push(
            "Closed-loop verify: checkpoint + world_hash (prefer over capture_frame).".into(),
        );
        efficiency_notes.push("Hash after mutate; undo restores prior hash.".into());
    } else if regex_any(
        &g,
        &[
            "unity pack",
            "unity asset",
            "asset store",
            "unreal market",
            "marketplace pack",
            "paid pack",
            "import paid",
            "convert unity",
            "convert unreal",
        ],
    ) {
        let unreal = regex_any(&g, &["unreal", "marketplace", "uasset"]);
        if unreal {
            steps.push(json!({
                "tool": "convert_unreal_export",
                "args": { "prefab": "paid_unreal", "mesh": "stub://idle,walk", "textures": [] }
            }));
        } else {
            steps.push(json!({
                "tool": "convert_unity_pack",
                "args": { "prefab": "paid_unity", "mesh": "stub://idle,walk", "textures": [] }
            }));
        }
        steps.push(json!({ "tool": "list_catalog", "args": {} }));
        steps.push(json!({ "tool": "scorecard", "args": {} }));
        rationale.push(
            "Paid store recipe: legal export (glTF/FBX) → convert_*/import_paid_pack → catalog. Never crack .uasset/.unitypackage."
                .into(),
        );
        efficiency_notes.push(
            "User must export via Unity/Unreal editors first; agents only register exports.".into(),
        );
    } else if regex_any(
        &g,
        &[
            "port unity",
            "port unreal",
            "port godot",
            "port bevy",
            "game port",
            "scene port",
            "blueprint latch",
            "gdscript",
            "bevy schedule",
            "migrate unity",
            "migrate godot",
        ],
    ) {
        let engine = if regex_any(&g, &["unreal", "blueprint"]) {
            "unreal"
        } else if regex_any(&g, &["godot", "gdscript", "tscn"]) {
            "godot"
        } else if regex_any(&g, &["bevy"]) {
            "bevy"
        } else {
            "unity"
        };
        steps.push(json!({
            "tool": "game_port",
            "args": { "engine": engine, "apply": true }
        }));
        steps.push(json!({ "tool": "world_hash", "args": {} }));
        steps.push(json!({ "tool": "scorecard", "args": {} }));
        rationale.push(
            "GamePort: legal structure export → scene_port/blueprint_latch/gdscript_map/bevy_schedule_bridge. Assets via PackLatch. No DRM."
                .into(),
        );
        efficiency_notes.push(
            "One game_port(+apply) vs dozens of rewrite steps in Unity/Unreal/Godot/Bevy.".into(),
        );
    } else if regex_any(&g, &["scorecard", "compare", "vs unreal", "vs bevy"]) {
        steps.push(json!({ "tool": "benchmark", "args": { "instances": 2000 } }));
        steps.push(json!({ "tool": "scorecard", "args": {} }));
        steps.push(json!({ "tool": "list_catalog", "args": {} }));
        rationale.push("Evidence path: measure then scorecard + catalog honesty.".into());
    } else {
        if regex_any(&g, &["neon", "storm", "ember", "crystal", "dusk"]) {
            let mood = if g.contains("neon") {
                "neon"
            } else if g.contains("storm") {
                "storm"
            } else if g.contains("ember") || g.contains("fire") {
                "ember"
            } else if g.contains("crystal") || g.contains("ice") {
                "crystal"
            } else {
                "dusk"
            };
            steps.push(json!({ "tool": "set_mood", "args": { "mood": mood } }));
            rationale.push(format!("Mood cue → set_mood({mood})."));
        }
        let prompt: String = goal.chars().take(240).collect();
        steps.push(json!({ "tool": "compose", "args": { "prompt": prompt } }));
        rationale.push("Fuzzy authoring → single compose call.".into());
        efficiency_notes
            .push("One compose per intent; refine with set_transform/set_material.".into());
    }

    if regex_any(&g, &["cinematic", "look", "camera", "view"]) {
        steps.push(json!({
            "tool": "set_camera",
            "args": { "x": 0, "y": 7, "z": 16, "yaw": 0.1, "pitch": -0.28 }
        }));
        rationale.push("Camera framing pass.".into());
    }

    steps.push(json!({ "tool": "observe", "args": { "limit": 16, "digest": true, "delta": true } }));
    rationale.push("Re-observe digest delta (hash-coupled) to verify.".into());
    efficiency_notes.push("digest+delta observe for tool-loop tokens; h carries world_hash.".into());
    efficiency_notes.push(
        "Unreal/Bevy win native sim; Aether wins agent tool-loop latency + zero-install.".into(),
    );

    json!({
        "goal": goal,
        "rationale": rationale,
        "steps": steps,
        "efficiency_notes": efficiency_notes,
    })
}

fn regex_any(hay: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| hay.contains(n))
}

/// Match `\b(\d{3,5})\b` — crowd counts.
fn count_3_to_5(g: &str) -> Option<u32> {
    let bytes = g.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let len = i - start;
            if (3..=5).contains(&len) {
                let before_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
                let after_ok = i == bytes.len() || !bytes[i].is_ascii_alphanumeric();
                if before_ok && after_ok {
                    if let Some(n) = std::str::from_utf8(&bytes[start..i])
                        .ok()
                        .and_then(|s| s.parse::<u32>().ok())
                    {
                        return Some(n);
                    }
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_goal_observes() {
        let p = plan_goal("");
        assert_eq!(p["steps"].as_array().unwrap().len(), 1);
        assert_eq!(p["steps"][0]["tool"], "observe");
        assert_eq!(p["steps"][0]["args"]["digest"], true);
    }

    #[test]
    fn verify_plan_uses_world_hash() {
        let p = plan_goal("closed loop verify world hash");
        let tools: Vec<&str> = p["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["tool"].as_str().unwrap())
            .collect();
        assert!(tools.contains(&"undo_checkpoint"));
        assert!(tools.contains(&"world_hash"));
        assert!(p["steps"].as_array().unwrap().iter().all(|s| {
            s["tool"] != "observe" || s["args"]["digest"].as_bool() == Some(true)
        }));
    }

    #[test]
    fn neon_yard_loads_scene() {
        let p = plan_goal("neon yard with cinematic camera");
        let tools: Vec<&str> = p["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["tool"].as_str().unwrap())
            .collect();
        assert!(tools.contains(&"load_scene"));
        assert!(tools.contains(&"set_camera"));
    }

    #[test]
    fn crowd_burst() {
        let p = plan_goal("swarm of 4000 neon units");
        let burst = p["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["tool"] == "burst_spawn")
            .unwrap();
        assert_eq!(burst["args"]["count"], 4000);
    }
}
