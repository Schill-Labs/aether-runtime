use aether_host::{AppConfig, McpDispatcher, NativeAgentSession};
use serde_json::json;

#[test]
fn ui_input_audio_agent_tools_validate_schemas_and_execute_end_to_end() {
    // 1. Verify every tool is registered in McpDispatcher and rejects unknown properties.
    let tools = McpDispatcher::tool_definitions();
    for name in [
        "ui_screen_set",
        "ui_bind_value",
        "ui_capture",
        "ui_inspect",
        "input_list_actions",
        "input_rebind",
        "input_inject_test",
        "audio_play_at",
        "audio_measure_loudness",
        "audio_music_control",
    ] {
        assert!(
            tools.iter().any(|t| t["name"].as_str() == Some(name)),
            "tool '{name}' must be registered in McpDispatcher"
        );
        assert!(
            McpDispatcher::validate_args(name, &json!({ "__bogus_field__": 123 })).is_err(),
            "tool '{name}' schema must reject unknown properties"
        );
    }

    let mut session = NativeAgentSession::open(AppConfig::default()).expect("open NativeAgentSession");

    // 2. UI tools: author screen from data, bind values, inspect layout, capture UI alone to PNG.
    let set_res = session
        .call_tool("ui_screen_set", json!({ "preset": "data_hud" }))
        .expect("ui_screen_set");
    assert_eq!(set_res["ok"], true);

    let bind_res = session
        .call_tool(
            "ui_bind_value",
            json!({
                "values": {
                    "ammo_mag": 17,
                    "ammo_reserve": 64,
                    "health": 45.0,
                    "interact_verb": "Open Med Locker"
                }
            }),
        )
        .expect("ui_bind_value");
    assert_eq!(bind_res["ok"], true);

    let inspect = session
        .call_tool("ui_inspect", json!({ "width": 1280, "height": 720 }))
        .expect("ui_inspect");
    assert!(inspect["quad_count"].as_u64().unwrap_or(0) > 5);
    assert!(inspect["text_runs"].as_u64().unwrap_or(0) >= 2);

    let cap_rel = "target/test_ui_alone_capture.png";
    let cap = session
        .call_tool(
            "ui_capture",
            json!({
                "width": 640,
                "height": 360,
                "clear_color": [0.04, 0.05, 0.06, 1.0],
                "path": "./target/test_ui_alone_capture.png"
            }),
        )
        .expect("ui_capture");
    assert_eq!(cap["ok"], true);
    assert_eq!(cap["path"], cap_rel, "ui_capture must return normalized project-root relative path");
    assert!(cap["sha256"].as_str().unwrap_or("").len() == 64);
    let abs_cap = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join(cap_rel);
    let png_bytes = std::fs::read(&abs_cap).expect("capture PNG must exist under project root");
    assert_eq!(&png_bytes[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    // Decode PNG pixels and verify exact dimensions + non-blank rendered UI content
    let decoder = png::Decoder::new(std::io::Cursor::new(&png_bytes));
    let mut reader = decoder.read_info().expect("valid PNG header");
    let mut decoded = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut decoded).expect("decode PNG frame");
    assert_eq!((info.width, info.height), (640, 360));
    let non_bg_pixels = decoded
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0] > 40 || px[1] > 40 || px[2] > 40)
        .count();
    assert!(
        non_bg_pixels > 200,
        "ui_capture PNG must contain visible rendered UI pixels, got {non_bg_pixels}"
    );
    let _ = std::fs::remove_file(&abs_cap);

    // 3. Input tools: list actions, detect conflict, rebind KBM + Gamepad, inject event.
    let listed = session
        .call_tool("input_list_actions", json!({ "context": "on_foot" }))
        .expect("input_list_actions");
    assert_eq!(listed["contexts"].as_array().unwrap().len(), 1);

    let conflict = session
        .call_tool(
            "input_rebind",
            json!({
                "context": "on_foot",
                "action": "interact",
                "source_kind": "key",
                "source_value": "space",
                "allow_swap": false
            }),
        )
        .expect("input_rebind conflict check");
    assert_eq!(conflict["result"]["applied"], false);

    let rebind_ok = session
        .call_tool(
            "input_rebind",
            json!({
                "context": "on_foot",
                "action": "interact",
                "source_kind": "key",
                "source_value": "g"
            }),
        )
        .expect("input_rebind G");
    assert_eq!(rebind_ok["result"]["applied"], true);
    assert_eq!(rebind_ok["glyph"]["label"], "G");

    let injected = session
        .call_tool("input_inject_test", json!({ "key": "g" }))
        .expect("input_inject_test");
    let evs = injected["events"].as_array().unwrap();
    assert!(
        evs.iter().any(|e| e["action"] == "interact"),
        "injecting rebound key G must trigger interact"
    );

    // 4. Audio tools: play spatial sound, measure loudness at near vs far, control music crossfade.
    let play = session
        .call_tool(
            "audio_play_at",
            json!({
                "preset": "tone",
                "freq_hz": 520.0,
                "position": [0.0, 1.5, -5.0],
                "bus": "world",
                "base_db_spl": 90.0,
                "looping": true
            }),
        )
        .expect("audio_play_at");
    assert!(play["voice_id"].as_u64().unwrap_or(0) >= 1);
    assert_eq!(play["live_audio_device_attached"], false);
    assert!(play["mixed_rms_db"].as_f64().unwrap_or(-96.0) > -60.0);

    let near = session
        .call_tool("audio_measure_loudness", json!({ "position": [0.0, 1.5, -3.0] }))
        .expect("measure near");
    let far = session
        .call_tool("audio_measure_loudness", json!({ "position": [0.0, 1.5, -25.0] }))
        .expect("measure far");
    let near_db = near["report"]["total_db_spl"].as_f64().unwrap();
    let far_db = far["report"]["total_db_spl"].as_f64().unwrap();
    assert!(
        near_db > far_db + 12.0,
        "near sound ({near_db} dB) must be significantly louder than far ({far_db} dB)"
    );

    let m1 = session
        .call_tool("audio_music_control", json!({ "action": "play", "track_name": "calm_a", "freq_hz": 180.0 }))
        .expect("music play");
    assert_eq!(m1["current_track"], "calm_a");
    assert_eq!(m1["live_audio_device_attached"], false);
    assert!(m1["mixed_rms_db"].as_f64().unwrap_or(-96.0) > -60.0);

    let m2 = session
        .call_tool("audio_music_control", json!({ "action": "crossfade", "track_name": "storm_b", "freq_hz": 320.0, "crossfade_s": 2.0 }))
        .expect("music crossfade");
    assert_eq!(m2["next_track"], "storm_b");
    let xf_prog = m2["crossfade_progress"].as_f64().unwrap_or(0.0);
    assert!(
        xf_prog > 0.0 && xf_prog < 1.0,
        "music crossfade must advance mixer and report progress in (0, 1), got {xf_prog}"
    );

    // 5. Challenger: path confinement in ui_capture / input_rebind and invalid preset must be rejected.
    for bad_cap in ["../escape.png", "Cargo.toml", "src/lib.rs", "evidence/out.txt"] {
        assert!(
            session.call_tool("ui_capture", json!({ "path": bad_cap })).is_err(),
            "ui_capture must reject disallowed path '{bad_cap}'"
        );
    }
    for bad_save in ["Cargo.toml", "../outside.json", "src/settings.json", "saves/bad.txt"] {
        assert!(
            session
                .call_tool(
                    "input_rebind",
                    json!({
                        "context": "on_foot",
                        "action": "interact",
                        "source_kind": "key",
                        "source_value": "g",
                        "save_path": bad_save
                    })
                )
                .is_err(),
            "input_rebind must reject disallowed save_path '{bad_save}'"
        );
    }
    assert!(
        session
            .call_tool("ui_screen_set", json!({ "preset": "nonexistent_preset" }))
            .is_err(),
        "ui_screen_set must reject unknown presets"
    );
}
