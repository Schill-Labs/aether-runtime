//! Host tool handlers for deterministic headless playtest execution and replay verification:
//! - `playtest_run`: load scene, run fixed-tick simulation with scripted inputs and assertions.
//! - `playtest_replay`: re-run a recorded playtest and verify per-tick hashes or report first divergence.

use crate::agent_eyes::{format_eyes_error, relative_display_path, resolve_project_path};
use crate::app::NativeAgentSession;
use aether_agent::{get_scene, list_scene_names, SceneDoc};
use aether_core::playtest::{
    extract_sim_entities, replay_playtest, run_playtest, InputTimelineEntry, PlaytestAssertion,
    PlaytestConfig, PlaytestRecording, MAX_PLAYTEST_TICKS,
};
use aether_core::world_doc::{MeshRef, Transform, UnifiedScene};
use glam::{EulerRot, Quat, Vec3};
use serde_json::{json, Value};
use std::fs;

fn scene_doc_to_unified(doc: &SceneDoc) -> UnifiedScene {
    let mut scene = UnifiedScene::new(&doc.name);
    for ent in &doc.entities {
        let id = scene.spawn(&ent.name);
        if let Some(e) = scene.get_mut(id) {
            let s = ent.scale.unwrap_or(1.0);
            let pos = ent.position.unwrap_or([0.0, 0.0, 0.0]);
            let rot = Quat::from_euler(EulerRot::YXZ, ent.yaw.unwrap_or(0.0), 0.0, 0.0);
            e.transform = Transform::from_trs(
                Vec3::new(pos[0], pos[1], pos[2]),
                rot,
                Vec3::splat(s),
            );
            if let Some(tags) = &ent.tags {
                for t in tags {
                    e.tags.insert(t.clone());
                }
            }
            if !ent.prefab.trim().is_empty() {
                e.tags.insert(ent.prefab.clone());
            }
            e.mesh = Some(MeshRef {
                asset_path: format!(
                    "primitive:{}",
                    if ent.prefab.trim().is_empty() {
                        "cube"
                    } else {
                        ent.prefab.as_str()
                    }
                ),
                ..Default::default()
            });
        }
    }
    scene.propagate_transforms();
    scene
}

fn load_scene_for_playtest(
    session: &NativeAgentSession,
    scene_arg: Option<&str>,
    field: &str,
    tool: &str,
) -> Result<(UnifiedScene, String), String> {
    let raw = match scene_arg {
        None => "current",
        Some(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Err(format_eyes_error(
                    tool,
                    field,
                    "'current', a bundled scene name (e.g. 'agent_demo'), or a project-relative .aether / .json scene path",
                    &format!("field '{field}' cannot be empty"),
                ));
            }
            trimmed
        }
    };
    if raw.eq_ignore_ascii_case("current") {
        let mut s = session.unified_bridge().scene.clone();
        s.propagate_transforms();
        let label = if s.name.is_empty() {
            "current".to_string()
        } else {
            s.name.clone()
        };
        return Ok((s, label));
    }

    // Check bundled scene names first (e.g. "agent_demo", "arena", "atrium").
    if !raw.contains('/') && !raw.contains('\\') && !raw.ends_with(".aether") && !raw.ends_with(".json") {
        if let Some(doc) = get_scene(raw) {
            return Ok((scene_doc_to_unified(doc), doc.name.clone()));
        }
        let available = list_scene_names();
        return Err(format_eyes_error(
            tool,
            field,
            &format!(
                "'current', a bundled scene name ({available:?}), or a project-relative .aether / .json scene file"
            ),
            &format!("unknown scene '{raw}'"),
        ));
    }

    let path = resolve_project_path(raw, field, tool, true)?;
    let text = fs::read_to_string(&path).map_err(|e| {
        format_eyes_error(
            tool,
            field,
            "readable .aether or .json scene file inside project folder",
            &format!("failed to read '{}': {e}", relative_display_path(&path)),
        )
    })?;

    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "aether" {
        let mut s = UnifiedScene::from_aether_text(&text).map_err(|e| {
            format_eyes_error(
                tool,
                field,
                "valid .aether text scene file",
                &format!("failed to parse '{}': {e}", relative_display_path(&path)),
            )
        })?;
        s.propagate_transforms();
        Ok((s, relative_display_path(&path)))
    } else if ext == "json" {
        let doc: SceneDoc = serde_json::from_str(&text).map_err(|e| {
            format_eyes_error(
                tool,
                field,
                "valid Aether scene JSON (SceneDoc format, e.g. public/scenes/agent_demo.json)",
                &format!("failed to parse '{}': {e}", relative_display_path(&path)),
            )
        })?;
        Ok((scene_doc_to_unified(&doc), relative_display_path(&path)))
    } else {
        Err(format_eyes_error(
            tool,
            field,
            "file with .aether or .json extension inside project folder",
            &format!("unsupported scene extension '.{ext}'"),
        ))
    }
}

pub(crate) fn playtest_run_cmd(
    session: &NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    const TOOL: &str = "playtest_run";
    let scene_str = args["scene"].as_str();
    let (scene, scene_label) = load_scene_for_playtest(session, scene_str, "scene", TOOL)?;

    let ticks = args["ticks"].as_u64().ok_or_else(|| {
        format_eyes_error(
            TOOL,
            "ticks",
            &format!("integer in 1..={MAX_PLAYTEST_TICKS}"),
            &format!("got {}", args["ticks"]),
        )
    })?;
    if ticks == 0 || ticks > u64::from(MAX_PLAYTEST_TICKS) {
        return Err(format_eyes_error(
            TOOL,
            "ticks",
            &format!("integer in 1..={MAX_PLAYTEST_TICKS}"),
            &format!("ticks={ticks} out of range"),
        ));
    }

    let dt = args["dt"].as_f64().unwrap_or(1.0 / 60.0) as f32;
    if !dt.is_finite() || dt <= 0.0 || dt > 0.5 {
        return Err(format_eyes_error(
            TOOL,
            "dt",
            "finite float in (0.0, 0.5]",
            &format!("got {dt}"),
        ));
    }

    let seed = args["seed"].as_u64().unwrap_or(0);
    let player = args["player"].as_str().map(str::to_string);
    let goal_radius = args["goal_radius"].as_f64().unwrap_or(1.5) as f32;
    let player_speed = args["player_speed"].as_f64().unwrap_or(8.0) as f32;

    let inputs: Vec<InputTimelineEntry> = match args.get("inputs") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| {
            format_eyes_error(
                TOOL,
                "inputs",
                "array of { start_tick, end_tick, keys?, move_axis?, yaw_deg?, jump?, damage_target?, heal_target?, emit_event? }",
                &e.to_string(),
            )
        })?,
    };
    for (idx, inp) in inputs.iter().enumerate() {
        if inp.end_tick < inp.start_tick {
            return Err(format_eyes_error(
                TOOL,
                &format!("inputs[{idx}]"),
                "end_tick >= start_tick",
                &format!("start_tick={} > end_tick={}", inp.start_tick, inp.end_tick),
            ));
        }
    }

    let assertions: Vec<PlaytestAssertion> = match args.get("assertions") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| {
            format_eyes_error(
                TOOL,
                "assertions",
                "array of assertions with kind in entity_exists|position_in_bounds|health|event_fired|outcome",
                &e.to_string(),
            )
        })?,
    };

    let record_path = match args.get("record_path") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(resolve_project_path(s, "record_path", TOOL, false)?),
        Some(other) => {
            return Err(format_eyes_error(
                TOOL,
                "record_path",
                "project-relative JSON path string",
                &format!("got {other}"),
            ));
        }
    };

    let initial_entities = extract_sim_entities(&scene, player.as_deref());
    let config = PlaytestConfig {
        scene_label: scene_label.clone(),
        ticks: ticks as u32,
        dt,
        seed,
        player,
        goal_radius,
        player_speed,
        gravity: -9.81,
        fall_kill_y: -20.0,
        inputs,
        assertions,
    };

    let report = run_playtest(initial_entities, config)
        .map_err(|e| format_eyes_error(TOOL, "config", "valid playtest parameters", &e))?;

    let mut written_record_path: Option<String> = None;
    if let Some(rp) = record_path {
        if let Some(parent) = rp.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                format_eyes_error(
                    TOOL,
                    "record_path",
                    "writable path inside project folder",
                    &format!("failed to create dir: {e}"),
                )
            })?;
        }
        let json_bytes = serde_json::to_vec_pretty(&report.recording)
            .map_err(|e| format!("serialize recording: {e}"))?;
        fs::write(&rp, &json_bytes).map_err(|e| {
            format_eyes_error(
                TOOL,
                "record_path",
                "writable JSON file inside project folder",
                &format!("failed to write recording: {e}"),
            )
        })?;
        written_record_path = Some(relative_display_path(&rp));
    }

    Ok(json!({
        "ok": true,
        "passed": report.passed,
        "scene": report.scene,
        "ticks": report.ticks,
        "dt": report.dt,
        "seed": report.seed,
        "outcome": report.outcome,
        "world_hash": report.world_hash,
        "assertions": report.assertions,
        "events": report.events,
        "final_entities": report.final_entities,
        "frame_time_stats": report.frame_time_stats,
        "memory_stats": report.memory_stats,
        "record_path": written_record_path,
        "recording": report.recording,
    }))
}

pub(crate) fn playtest_replay_cmd(
    session: &NativeAgentSession,
    args: &Value,
) -> Result<Value, String> {
    const TOOL: &str = "playtest_replay";

    let recording: PlaytestRecording = if let Some(path_str) = args["recording_path"].as_str() {
        let rp = resolve_project_path(path_str, "recording_path", TOOL, true)?;
        let raw = fs::read_to_string(&rp).map_err(|e| {
            format_eyes_error(
                TOOL,
                "recording_path",
                "readable playtest recording JSON inside project folder",
                &format!("failed to read '{}': {e}", relative_display_path(&rp)),
            )
        })?;
        serde_json::from_str(&raw).map_err(|e| {
            format_eyes_error(
                TOOL,
                "recording_path",
                "valid PlaytestRecording JSON produced by playtest_run",
                &format!("corrupt recording '{}': {e}", relative_display_path(&rp)),
            )
        })?
    } else if let Some(rec_val) = args.get("recording").filter(|v| !v.is_null()) {
        serde_json::from_value(rec_val.clone()).map_err(|e| {
            format_eyes_error(
                TOOL,
                "recording",
                "valid PlaytestRecording object returned by playtest_run",
                &format!("invalid recording object: {e}"),
            )
        })?
    } else {
        return Err(format_eyes_error(
            TOOL,
            "recording_path / recording",
            "either 'recording_path' (project-relative JSON path) or inline 'recording' object",
            "neither 'recording_path' nor 'recording' was provided",
        ));
    };

    let entities_override = if let Some(scene_ovr) = args["scene_override"].as_str() {
        let (scene, _) = load_scene_for_playtest(session, Some(scene_ovr), "scene_override", TOOL)?;
        Some(extract_sim_entities(
            &scene,
            recording.config.player.as_deref(),
        ))
    } else {
        None
    };

    let rep = replay_playtest(&recording, entities_override)
        .map_err(|e| format_eyes_error(TOOL, "recording", "valid playtest recording", &e))?;

    Ok(json!({
        "ok": true,
        "matched": rep.matched,
        "diverged_tick": rep.diverged_tick,
        "expected_tick_hash": rep.expected_tick_hash,
        "actual_tick_hash": rep.actual_tick_hash,
        "expected_world_hash": rep.expected_world_hash,
        "actual_world_hash": rep.actual_world_hash,
        "ticks_verified": rep.ticks_verified,
        "total_ticks": rep.total_ticks,
        "frame_time_stats": rep.frame_time_stats,
        "detail": rep.detail,
    }))
}
