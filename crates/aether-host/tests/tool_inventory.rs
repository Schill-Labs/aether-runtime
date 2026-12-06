//! `docs/agent/tool_inventory.json` is generated from the registered tool surface, so it
//! cannot drift from the code, and no pipeline tool may be a stub.
//!
//! Regenerate with `AETHER_WRITE_INVENTORY=1 cargo test -p aether-host --test tool_inventory`.
//!
//! What comes from code: the set of tools (every name `tools/list` returns), the handler arm
//! (without a line number) and the entries of the pipeline tools. What is carried over from the audit
//! (`class`, `module`, `note`) is read from the previous file; a registered tool the audit never
//! saw is `unaudited` (an honest "nobody has read this handler"), and the test fails if such a
//! tool is a pipeline tool.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};

const AGENT_DISPATCH: &str = "crates/aether-agent/src/dispatch.rs";
const HOST_APP: &str = "crates/aether-host/src/app.rs";
const PIPELINE_MODULE: &str = "crates/aether-host/src/pipeline_tools.rs";

/// A tool is a pipeline tool when it imports, validates, fixes, plans, gates, cooks, packages,
/// packs, ships or generates assets.
fn is_pipeline_tool(name: &str) -> bool {
    const WORDS: &[&str] = &[
        "asset", "cook", "import", "pack", "ship", "vault", "pak", "gen_", "generate", "convert",
        "latch_cook", "bake", "lod", "greybox", "export",
    ];
    WORDS.iter().any(|w| name.contains(w))
}

/// Tools read after the original audit: `(class, module, note)`.
fn audited_since(name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match name {
        "world_init_or_import" => Some((
            "real",
            "crates/aether-host/src/agent_world.rs",
            "initialises the procedural world or imports a 16-bit heightmap into the world state",
        )),
        _ => None,
    }
}

/// `file.rs:123 text` -> `file.rs text`, `(965)` style suffixes dropped.
fn strip_line_numbers(handler: &str) -> String {
    let mut out = String::with_capacity(handler.len());
    let bytes: Vec<char> = handler.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == ':' && i > 0 && bytes.get(i + 1).is_some_and(char::is_ascii_digit) {
            let mut j = i + 1;
            while bytes.get(j).is_some_and(char::is_ascii_digit) {
                j += 1;
            }
            i = j;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn registered() -> BTreeSet<String> {
    aether_host::mcp_tool_definitions()
        .iter()
        .filter_map(|d| d["name"].as_str().map(str::to_string))
        .collect()
}

/// The first line of `file` that is a match arm for `name`.
fn arm_line(lines: &[String], name: &str) -> Option<usize> {
    let quoted = format!("\"{name}\"");
    lines.iter().position(|line| {
        let t = line.trim();
        let Some(at) = t.find(&quoted) else {
            return false;
        };
        let after = t[at + quoted.len()..].trim_start();
        after.starts_with("=>") || after.starts_with('|')
    })
}

fn read_lines(rel: &str) -> Vec<String> {
    fs::read_to_string(repo_root().join(rel))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

fn previous() -> BTreeMap<String, Value> {
    let text = fs::read_to_string(repo_root().join("docs/agent/tool_inventory.json"))
        .unwrap_or_else(|_| "[]".to_string());
    let list: Vec<Value> = serde_json::from_str(&text).expect("inventory is JSON");
    list.into_iter()
        .filter_map(|v| v["tool"].as_str().map(|n| (n.to_string(), v.clone())))
        .collect()
}

fn generate() -> Vec<Value> {
    let registered = registered();
    let old = previous();
    let agent = read_lines(AGENT_DISPATCH);
    let host = read_lines(HOST_APP);
    let pipeline: BTreeSet<&str> = aether_host::pipeline_tools::TOOLS.iter().copied().collect();
    let mut out = Vec::new();
    for name in &registered {
        if pipeline.contains(name.as_str()) {
            out.push(json!({
                "tool": name,
                "class": "real",
                "module": PIPELINE_MODULE,
                "handler": format!("{HOST_APP} PIPELINE HOOK arm -> {PIPELINE_MODULE} call()"),
                "note": aether_host::pipeline_tools::inventory_note(name).unwrap_or(""),
                "surface": "aether-host",
            }));
            continue;
        }
        if let Some((class, module, note)) = audited_since(name) {
            out.push(json!({
                "tool": name,
                "class": class,
                "module": module,
                "handler": format!("{HOST_APP}: world tools are served by {module} try_dispatch_world_tool"),
                "note": note,
                "surface": "aether-host",
            }));
            continue;
        }
        // A previous run's "nobody has read this" record is not an audit result.
        let audited = old
            .get(name)
            .filter(|e| e["class"] != "unaudited" && e["class"] != "unclassified");
        let mut entry = audited.cloned().unwrap_or_else(|| {
            json!({
                "tool": name,
                "class": "unaudited",
                "module": "",
                "handler": "",
                "note": "registered tool the audit has not read yet",
                "surface": "aether-host",
            })
        });
        if let Some(obj) = entry.as_object_mut() {
            obj.remove("removed_in_this_change");
            let surface = obj.get("surface").and_then(Value::as_str).unwrap_or("aether-host");
            let (file, lines) = if surface == "aether-agent" {
                (AGENT_DISPATCH, &agent)
            } else {
                (HOST_APP, &host)
            };
            // No line number: other branches edit these files, and a line would make every
            // unrelated edit change the inventory. The arm's presence is what is checked.
            if arm_line(lines, name).is_some() {
                obj.insert(
                    "handler".into(),
                    json!(format!("{file} dispatch arm \"{name}\"")),
                );
            }
        }
        if let Some(obj) = entry.as_object_mut() {
            if let Some(h) = obj.get("handler").and_then(Value::as_str) {
                let stripped = strip_line_numbers(h);
                obj.insert("handler".into(), json!(stripped));
            }
        }
        out.push(entry);
    }
    // Tools the audit listed that no longer exist are kept as records of what was removed.
    for (name, record) in &old {
        if !registered.contains(name) {
            let mut entry = record.clone();
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("class".into(), json!("removed"));
                obj.insert("removed_in_this_change".into(), json!(true));
                obj.remove("handler");
            }
            out.push(entry);
        }
    }
    out.sort_by(|a, b| a["tool"].as_str().cmp(&b["tool"].as_str()));
    out
}

fn pretty(list: &[Value]) -> String {
    let mut text = serde_json::to_string_pretty(list).expect("json");
    text.push('\n');
    text
}

#[test]
fn inventory_is_generated_from_the_registered_tools() {
    let list = generate();
    let text = pretty(&list);
    let path = repo_root().join("docs/agent/tool_inventory.json");
    if std::env::var_os("AETHER_WRITE_INVENTORY").is_some() {
        fs::write(&path, &text).expect("write inventory");
    }
    let on_disk = fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert_eq!(
        on_disk, text,
        "docs/agent/tool_inventory.json drifted from the registered tools; regenerate with AETHER_WRITE_INVENTORY=1"
    );
}

#[test]
fn every_pipeline_tool_is_audited() {
    let unaudited: Vec<String> = generate()
        .iter()
        .filter(|e| e["class"] == "unaudited")
        .filter_map(|e| e["tool"].as_str())
        .filter(|name| is_pipeline_tool(name))
        .map(str::to_string)
        .collect();
    assert!(
        unaudited.is_empty(),
        "read these pipeline tools' handlers and classify them: {unaudited:?}"
    );
}

#[test]
fn no_pipeline_tool_is_a_stub() {
    let list = generate();
    let stubs: Vec<String> = list
        .iter()
        .filter(|e| e["class"] == "stub")
        .filter_map(|e| e["tool"].as_str())
        .filter(|name| is_pipeline_tool(name))
        .map(str::to_string)
        .collect();
    assert!(stubs.is_empty(), "pipeline tools marked stub: {stubs:?}");
}

#[test]
fn removed_pipeline_stubs_are_gone_from_the_surface() {
    let registered = registered();
    for name in [
        "cook_latch",
        "build_latch",
        "ship_latch",
        "vault_latch",
        "cook_seal",
        "ship_artifact",
    ] {
        assert!(!registered.contains(name), "{name} is registered again");
    }
}

#[test]
fn the_six_agent_pipeline_tools_are_registered_with_strict_schemas() {
    let defs = aether_host::mcp_tool_definitions();
    for name in aether_host::pipeline_tools::TOOLS {
        let def = defs
            .iter()
            .find(|d| d["name"] == *name)
            .unwrap_or_else(|| panic!("{name} is not registered"));
        let schema = &def["inputSchema"];
        assert_eq!(schema["type"], "object", "{name}");
        assert_eq!(schema["additionalProperties"], false, "{name} must reject unknown arguments");
    }
}
