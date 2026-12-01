//! Agent-consumable SoA component catalog + skill snippets.
//!
//! Aether wedge vs Bevy plugin hunting: one compact schema + recipe list that
//! coding agents compose via tools — **not** Bevy ECS ecosystem parity.
//! Keep under `shipping_not_winning` until a measured agent-compose win.

use serde_json::{json, Value};

/// SoA / bag components agents can query and mutate via tools.
pub const COMPONENTS: &[ComponentDef] = &[
    ComponentDef {
        id: "transform",
        kind: "bag",
        fields: &["x", "y", "z", "yaw", "pitch", "roll", "sx", "sy", "sz"],
        bytes: 36,
        tools: &["spawn", "set_transform", "editor_translate", "editor_rotate", "editor_scale"],
        query: "has:transform",
    },
    ComponentDef {
        id: "renderable",
        kind: "bag",
        fields: &["prefab", "material", "castShadow"],
        bytes: 24,
        tools: &["spawn", "set_material", "load_gltf"],
        query: "has:renderable",
    },
    ComponentDef {
        id: "rigidbody",
        kind: "soa",
        fields: &["px", "py", "pz", "vx", "vy", "vz", "radius", "inv_mass"],
        bytes: 32,
        tools: &["enable_physics", "impulse", "sim_step", "sim_stats"],
        query: "has:rigidbody",
    },
    ComponentDef {
        id: "animate",
        kind: "bag",
        fields: &["clip", "time", "speed", "looping"],
        bytes: 20,
        tools: &["play_anim", "define_clip_graph", "clip_graph_go", "play_gltf_clip"],
        query: "has:animate",
    },
];

/// Named recipes: ordered tool steps agents feed to `run_plan` (no Bevy crate hunt).
pub const SKILLS: &[EcsSkill] = &[
    EcsSkill {
        id: "knockable",
        need: &["transform", "renderable", "rigidbody"],
        steps: &[
            r#"{"tool":"spawn","args":{"kind":"orb","y":1}}"#,
            r#"{"tool":"enable_physics","args":{"id":"$last","radius":0.5}}"#,
            r#"{"tool":"impulse","args":{"id":"$last","y":4}}"#,
        ],
        why: "impulse-reactive prop — compose tools, not plugins",
    },
    EcsSkill {
        id: "animated_prop",
        need: &["transform", "renderable", "animate"],
        steps: &[
            r#"{"tool":"spawn","args":{"kind":"crystal","y":0.5}}"#,
            r#"{"tool":"set_material","args":{"id":"$last","material":"teal_glass"}}"#,
            r#"{"tool":"play_anim","args":{"id":"$last","clip":"idle_bob"}}"#,
        ],
        why: "visible + looping clip without anim BP / Bevy animation crate",
    },
    EcsSkill {
        id: "patrol_mover",
        need: &["transform", "renderable"],
        steps: &[
            r#"{"tool":"spawn","args":{"kind":"drone","y":1}}"#,
            r#"{"tool":"rebuild_nav","args":{}}"#,
            r#"{"tool":"path_follow","args":{"id":"$last","fx":0,"fz":0,"tx":6,"tz":6,"speed":4}}"#,
        ],
        why: "LaneBake MIT nav follow via tools — beats Recast/Detour lit. without GPL vendor",
    },
    EcsSkill {
        id: "verify_mutate",
        need: &["transform"],
        steps: &[
            r#"{"tool":"undo_checkpoint","args":{}}"#,
            r#"{"tool":"spawn","args":{"kind":"monolith"}}"#,
            r#"{"tool":"world_hash","args":{}}"#,
            r#"{"tool":"undo","args":{}}"#,
            r#"{"tool":"world_hash","args":{}}"#,
        ],
        why: "closed-loop agent verify; engines lack this as one recipe",
    },
];

#[derive(Clone, Copy)]
pub struct ComponentDef {
    pub id: &'static str,
    pub kind: &'static str,
    pub fields: &'static [&'static str],
    pub bytes: u32,
    pub tools: &'static [&'static str],
    pub query: &'static str,
}

#[derive(Clone, Copy)]
pub struct EcsSkill {
    pub id: &'static str,
    pub need: &'static [&'static str],
    pub steps: &'static [&'static str],
    pub why: &'static str,
}

fn component_json(c: &ComponentDef, compact: bool) -> Value {
    if compact {
        json!({
            "id": c.id,
            "k": c.kind,
            "f": c.fields,
            "b": c.bytes,
            "t": c.tools,
            "q": c.query,
        })
    } else {
        json!({
            "id": c.id,
            "kind": c.kind,
            "fields": c.fields,
            "bytes": c.bytes,
            "tools": c.tools,
            "query": c.query,
        })
    }
}

fn skill_json(s: &EcsSkill, compact: bool) -> Value {
    let steps: Vec<Value> = s
        .steps
        .iter()
        .filter_map(|raw| serde_json::from_str(raw).ok())
        .collect();
    if compact {
        json!({
            "id": s.id,
            "need": s.need,
            "n": steps.len(),
            "why": s.why,
        })
    } else {
        json!({
            "id": s.id,
            "need": s.need,
            "steps": steps,
            "why": s.why,
            "hint": "feed steps to run_plan; replace $last with prior spawn id",
        })
    }
}

/// Slim ecs block embedded in `list_catalog` (token-light).
pub fn ecs_catalog_summary() -> Value {
    json!({
        "wedge": "agent_soa_catalog",
        "not": "bevy_plugin_parity",
        "status": "shipping_not_winning",
        "components": COMPONENTS.iter().map(|c| c.id).collect::<Vec<_>>(),
        "skills": SKILLS.iter().map(|s| s.id).collect::<Vec<_>>(),
        "tool": "ecs_catalog",
        "note": "SoA schemas + skill snippets for agent compose; Bevy still wins ECS culture",
    })
}

/// Full / filtered catalog for the `ecs_catalog` tool.
pub fn ecs_catalog(section: &str, id: Option<&str>, compact: bool) -> Value {
    let want_c = matches!(section, "all" | "components" | "c");
    let want_s = matches!(section, "all" | "skills" | "s");

    let components: Vec<Value> = if want_c {
        COMPONENTS
            .iter()
            .filter(|c| id.map(|i| c.id == i).unwrap_or(true))
            .map(|c| component_json(c, compact))
            .collect()
    } else {
        Vec::new()
    };

    let skills: Vec<Value> = if want_s {
        SKILLS
            .iter()
            .filter(|s| id.map(|i| s.id == i).unwrap_or(true))
            .map(|s| skill_json(s, compact))
            .collect()
    } else {
        Vec::new()
    };

    if id.is_some() && components.is_empty() && skills.is_empty() {
        return json!({
            "ok": false,
            "error": "unknown id",
            "ids": {
                "components": COMPONENTS.iter().map(|c| c.id).collect::<Vec<_>>(),
                "skills": SKILLS.iter().map(|s| s.id).collect::<Vec<_>>(),
            },
        });
    }

    json!({
        "ok": true,
        "wedge": "agent_soa_catalog",
        "not": "bevy_plugin_parity",
        "status": "shipping_not_winning",
        "compact": compact,
        "components": components,
        "skills": skills,
        "tokens_hint": "prefer compact=true; use id= for one recipe",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_lists_ids() {
        let s = ecs_catalog_summary();
        assert_eq!(s["status"], "shipping_not_winning");
        assert_eq!(s["not"], "bevy_plugin_parity");
        assert!(s["components"].as_array().unwrap().iter().any(|v| v == "rigidbody"));
        assert!(s["skills"].as_array().unwrap().iter().any(|v| v == "knockable"));
    }

    #[test]
    fn skill_steps_parse() {
        let full = ecs_catalog("skills", Some("knockable"), false);
        assert_eq!(full["ok"], true);
        let steps = full["skills"][0]["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0]["tool"], "spawn");
    }

    #[test]
    fn compact_shorter_keys() {
        let c = ecs_catalog("components", Some("rigidbody"), true);
        let row = &c["components"][0];
        assert!(row.get("f").is_some());
        assert!(row.get("fields").is_none());
        assert_eq!(row["k"], "soa");
        assert_eq!(row["b"], 32);
    }

    #[test]
    fn unknown_id_errors() {
        let e = ecs_catalog("all", Some("bevy_reflect"), true);
        assert_eq!(e["ok"], false);
    }
}
