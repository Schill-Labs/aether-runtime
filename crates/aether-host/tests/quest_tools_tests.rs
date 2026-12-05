//! The quest, flag and Director tools, driven the way an agent drives them: by name with JSON.

use aether_host::quest_tools::TOOLS;
use aether_host::{mcp_tool_definitions, AppConfig, NativeAgentSession};
use serde_json::{json, Value};
use std::path::PathBuf;

fn session() -> NativeAgentSession {
    NativeAgentSession::open(AppConfig {
        width: 64,
        height: 36,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: false,
    })
    .expect("session")
}

fn asset(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

/// A scratch folder inside the project, as the tools see it (relative) and as the test does.
struct Scratch {
    relative: String,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let relative = format!(".quest-tools-test-{name}-{}", std::process::id());
        let _ = std::fs::remove_dir_all(asset(&relative));
        std::fs::create_dir_all(asset(&relative)).unwrap();
        Self { relative }
    }

    fn tool(&self, file: &str) -> String {
        format!("{}/{file}", self.relative)
    }

    fn disk(&self, file: &str) -> PathBuf {
        asset(&self.relative).join(file)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(asset(&self.relative));
    }
}

fn ok(session: &mut NativeAgentSession, tool: &str, args: Value) -> Value {
    let out = session
        .call(tool, args)
        .unwrap_or_else(|e| panic!("{tool}: {e}"));
    assert_eq!(out["ok"], true, "{tool}: {out}");
    out
}

fn err(session: &mut NativeAgentSession, tool: &str, args: Value) -> String {
    match session.call(tool, args) {
        Err(e) => e,
        Ok(out) => panic!("{tool} should have failed: {out}"),
    }
}

fn load_examples(session: &mut NativeAgentSession) {
    ok(
        session,
        "quest_load",
        json!({
            "seed": 7,
            "quest_paths": ["assets/quests/example_quests.json"],
            "director_path": "assets/director/example_director.json",
        }),
    );
}

fn step_of(session: &mut NativeAgentSession, quest: &str) -> String {
    let out = ok(session, "quest_inspect", json!({ "quest": quest }));
    out["instances"][0]["step"]
        .as_str()
        .unwrap_or("-")
        .to_string()
}

fn player(position: [f32; 3]) -> Value {
    json!({ "id": 1, "position": position })
}

#[test]
fn every_quest_tool_is_listed_with_a_closed_schema() {
    let listed = mcp_tool_definitions();
    for name in TOOLS {
        let tool = listed
            .iter()
            .find(|t| t["name"] == *name)
            .unwrap_or_else(|| panic!("{name} is not listed"));
        assert!(
            !tool["description"]
                .as_str()
                .unwrap()
                .starts_with("Execute Aether Agent runtime tool"),
            "{name} is not the host tool"
        );
    }
    let mut s = session();
    for name in TOOLS {
        let mut args = match *name {
            "quest_control" => json!({ "action": "start", "quest": "q", "owner": "world" }),
            "director_control" => json!({ "action": "request" }),
            "quest_save" | "quest_restore" => json!({ "path": "unused" }),
            _ => json!({}),
        };
        args["not_an_argument"] = json!(1);
        let e = err(&mut s, name, args);
        assert!(e.contains("not_an_argument"), "{name}: {e}");
    }
}

#[test]
fn an_agent_can_read_advance_save_and_restore_quests_and_flags() {
    let mut s = session();
    assert!(err(&mut s, "director_inspect", json!({})).contains("no director"));
    load_examples(&mut s);

    ok(
        &mut s,
        "quest_advance",
        json!({ "players": [player([0.0, 0.0, 0.0])], "events": [{ "type": "player_joined", "player": 1 }] }),
    );
    assert_eq!(step_of(&mut s, "example.outpost"), "arrive");

    // A malformed event rejects the whole call: the valid event before it must not apply.
    let e = err(
        &mut s,
        "quest_advance",
        json!({ "events": [
            { "type": "interacted", "player": 1, "entity": 1, "tags": ["gate.main"] },
            { "type": "interacted", "player": 1, "entity": 2, "tagz": [] }
        ] }),
    );
    assert!(e.contains("events[1]"), "{e}");
    assert_eq!(step_of(&mut s, "example.outpost"), "arrive");

    let advanced = ok(
        &mut s,
        "quest_advance",
        json!({ "events": [{ "type": "interacted", "player": 1, "entity": 1, "tags": ["gate.main"] }] }),
    );
    assert!(
        advanced["quests"].as_array().unwrap().len() >= 2,
        "{advanced}"
    );
    assert_eq!(step_of(&mut s, "example.outpost"), "gather");

    let skipped = ok(
        &mut s,
        "quest_control",
        json!({ "action": "skip_step", "quest": "example.outpost", "owner": "party:1" }),
    );
    assert_eq!(skipped["instance"]["step"], "build");
    assert!(err(
        &mut s,
        "quest_control",
        json!({ "action": "skip_step", "quest": "example.nothing", "owner": "party:1" }),
    )
    .contains("example.nothing"));

    assert_eq!(
        ok(
            &mut s,
            "world_flags",
            json!({ "action": "get", "id": "station.crates_found" })
        )["value"],
        0
    );
    ok(
        &mut s,
        "world_flags",
        json!({ "action": "add", "id": "station.crates_found", "amount": 2 }),
    );
    assert_eq!(
        ok(
            &mut s,
            "world_flags",
            json!({ "action": "get", "id": "station.crates_found" })
        )["value"],
        2
    );
    // The declared type is enforced.
    err(
        &mut s,
        "world_flags",
        json!({ "action": "set", "id": "station.crates_found", "value": true }),
    );
    let delta = ok(
        &mut s,
        "world_flags",
        json!({ "action": "delta", "player": 1 }),
    );
    let version = delta["replication"]["state"]["version"].as_u64().unwrap();
    let quiet = ok(
        &mut s,
        "world_flags",
        json!({ "action": "delta", "player": 1, "since": version }),
    );
    assert_eq!(quiet["replication"]["quests"], json!([]), "{quiet}");

    let dir = Scratch::new("save");
    let file = dir.tool("slot.questsave");
    ok(&mut s, "quest_save", json!({ "path": file }));
    let saved = ok(&mut s, "quest_inspect", json!({}))["instances"].clone();

    let mut other = session();
    assert!(err(&mut other, "quest_restore", json!({ "path": file })).contains("director"));
    load_examples(&mut other);
    ok(&mut other, "quest_restore", json!({ "path": file }));
    let restored = ok(&mut other, "quest_inspect", json!({}))["instances"].clone();
    let progress = |v: &Value| {
        v.as_array()
            .unwrap()
            .iter()
            .map(|i| (i["quest"].clone(), i["step"].clone(), i["history"].clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(progress(&restored), progress(&saved));
    assert_eq!(
        ok(
            &mut other,
            "world_flags",
            json!({ "action": "get", "id": "station.crates_found" })
        )["value"],
        2
    );
}

#[test]
fn a_requested_encounter_spawns_only_where_the_player_cannot_see() {
    let mut s = session();
    load_examples(&mut s);
    ok(
        &mut s,
        "quest_advance",
        json!({ "players": [player([0.0, 0.0, 0.0])], "events": [{ "type": "player_joined", "player": 1 }] }),
    );
    err(
        &mut s,
        "director_control",
        json!({ "action": "request", "event": "no_such_event" }),
    );
    err(
        &mut s,
        "director_control",
        json!({ "action": "set_tier", "tier": 99 }),
    );
    ok(
        &mut s,
        "director_control",
        json!({ "action": "request", "event": "final_wave" }),
    );

    // Open ground: nowhere is hidden, so nothing may appear.
    let open = ok(&mut s, "quest_advance", json!({ "dt": 30.0 }));
    let kinds = |v: &Value| {
        v["director"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["kind"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert!(!kinds(&open).contains(&"spawned".to_string()), "{open}");
    assert!(
        kinds(&open).contains(&"spawn_deferred".to_string()),
        "{open}"
    );

    // One long wall east of the player.
    let walled = ok(
        &mut s,
        "quest_advance",
        json!({ "dt": 30.0, "occluders": [{ "min": [20.0, -2.0, -90.0], "max": [22.0, 20.0, 90.0] }] }),
    );
    let spawned: Vec<&Value> = walled["director"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["kind"] == "spawned")
        .collect();
    assert!(!spawned.is_empty(), "{walled}");
    for n in &spawned {
        assert!(n["position"][0].as_f64().unwrap() > 22.0, "{n}");
        assert!(n["nearest_player_m"].as_f64().unwrap() >= 30.0, "{n}");
    }
    let state = ok(&mut s, "director_inspect", json!({}))["state"].clone();
    assert_eq!(state["agents"].as_array().unwrap().len(), spawned.len());

    ok(
        &mut s,
        "director_control",
        json!({ "action": "set_tension", "player": 1, "tension": 7.5 }),
    );
    let state = ok(&mut s, "director_inspect", json!({}))["state"].clone();
    assert_eq!(state["groups"][0]["tension"], 7.5);
}

#[test]
fn reload_takes_a_change_only_when_all_of_it_is_valid() {
    let mut s = session();
    let dir = Scratch::new("reload");
    let quests = dir.disk("quests.json");
    let director = dir.disk("director.json");
    std::fs::copy(asset("assets/quests/example_quests.json"), &quests).unwrap();
    std::fs::copy(asset("assets/director/example_director.json"), &director).unwrap();
    ok(
        &mut s,
        "quest_load",
        json!({ "quest_paths": [dir.tool("quests.json")], "director_path": dir.tool("director.json") }),
    );
    assert_eq!(
        ok(&mut s, "quest_reload", json!({}))["quests_reloaded"],
        false
    );

    let good_quests = std::fs::read_to_string(&quests).unwrap();
    let good_director = std::fs::read_to_string(&director).unwrap();
    std::fs::write(
        &quests,
        good_quests.replace("Set up the outpost", "Outpost, edited"),
    )
    .unwrap();
    std::fs::write(&director, "{ half a file").unwrap();
    err(&mut s, "quest_reload", json!({}));
    // The valid quest edit is neither applied nor forgotten.
    err(&mut s, "quest_reload", json!({}));
    let before = ok(
        &mut s,
        "quest_inspect",
        json!({ "quest": "example.outpost" }),
    );
    assert_eq!(before["definition"]["title"], "Set up the outpost");

    std::fs::write(&director, good_director).unwrap();
    let report = ok(&mut s, "quest_reload", json!({}));
    assert_eq!(report["quests_reloaded"], true, "{report}");
    let after = ok(
        &mut s,
        "quest_inspect",
        json!({ "quest": "example.outpost" }),
    );
    assert_eq!(after["definition"]["title"], "Outpost, edited");
}

#[test]
fn an_agent_can_edit_the_live_world_and_save_what_it_changed() {
    let mut s = session();
    load_examples(&mut s);
    ok(
        &mut s,
        "quest_advance",
        json!({ "players": [player([0.0, 0.0, 0.0])], "events": [{ "type": "player_joined", "player": 1 }] }),
    );
    let before = ok(
        &mut s,
        "quest_snapshot",
        json!({ "definitions": true, "schema": true }),
    );
    assert!(before["edit_schema"].to_string().contains("goto_step"));
    ok(
        &mut s,
        "quest_edit",
        json!({ "edit": { "op": "goto_step", "quest": "example.outpost", "owner": { "party": 1 }, "step": "hold" } }),
    );
    assert_eq!(step_of(&mut s, "example.outpost"), "hold");
    err(
        &mut s,
        "quest_edit",
        json!({ "edit": { "op": "set_tuning", "pointer": "/tick_s", "value": -1 } }),
    );
    err(
        &mut s,
        "quest_edit",
        json!({ "edit": { "op": "format_disk" } }),
    );
    err(&mut s, "quest_edit", json!({}));

    let dir = Scratch::new("edit");
    let tuning = dir.tool("tuned.director.json");
    ok(
        &mut s,
        "quest_edit",
        json!({ "edit": { "op": "set_tuning", "pointer": "/tick_s", "value": 2.5 }, "save_director": tuning }),
    );
    let written: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.disk("tuned.director.json")).unwrap())
            .unwrap();
    assert_eq!(written["tick_s"], 2.5);
    let after = ok(&mut s, "quest_snapshot", json!({ "definitions": true }));
    assert_eq!(after["definitions"]["director"]["tick_s"], 2.5);
    assert!(
        after["inspection"]["revision"]["definitions"].as_u64()
            > before["inspection"]["revision"]["definitions"].as_u64()
    );
    let (world, _) = s.quest_tools().world_mut();
    assert_eq!(world.director().unwrap().config().tick_s, 2.5);
}

#[test]
fn tool_paths_stay_inside_the_project() {
    let mut s = session();
    load_examples(&mut s);
    let dir = Scratch::new("paths");
    let outside = std::env::temp_dir().join(format!("aether-outside-{}", std::process::id()));
    std::fs::create_dir_all(&outside).unwrap();
    let escape = outside.join("slot.questsave");
    let bad_saves = [
        escape.to_string_lossy().into_owned(),
        "../outside.questsave".to_string(),
        dir.tool("../../outside.questsave"),
        "/outside.questsave".to_string(),
        "C:outside.questsave".to_string(),
        "Cargo.toml".to_string(),
        dir.tool("slot.json"),
        String::new(),
    ];
    for path in &bad_saves {
        for tool in ["quest_save", "quest_restore"] {
            let e = err(&mut s, tool, json!({ "path": path }));
            assert!(e.contains("refused"), "{tool} {path}: {e}");
        }
    }
    assert!(!escape.exists());
    for args in [
        json!({ "director_path": asset("assets/director/example_director.json") }),
        json!({ "director_path": "assets/../assets/director/example_director.json" }),
        json!({ "director_path": "Cargo.toml" }),
        json!({ "quest_paths": [outside] }),
        json!({ "quest_paths": ["Cargo.lock"] }),
    ] {
        let e = err(&mut s, "quest_load", args.clone());
        assert!(e.contains("refused"), "{args}: {e}");
    }
    // A refused save path leaves the edit unapplied.
    for (field, path) in [
        ("save_director", "Cargo.toml".to_string()),
        ("save_director", dir.tool("tuning.json")),
        ("save_quests", "../x.quests.json".to_string()),
    ] {
        let mut args =
            json!({ "edit": { "op": "set_tuning", "pointer": "/tick_s", "value": 9.0 } });
        args[field] = json!(path);
        assert!(err(&mut s, "quest_edit", args).contains("refused"));
    }
    let (world, _) = s.quest_tools().world_mut();
    assert_eq!(world.director().unwrap().config().tick_s, 3.0);
    let _ = std::fs::remove_dir_all(outside);
}
