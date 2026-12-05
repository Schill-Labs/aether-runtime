//! A scene authored with scripts attached to entities runs those scripts in the player's runtime:
//! the same path the shipped player takes every frame.

use aether_core::sim::SimInput;
use aether_core::world_doc::{GameVarValue, ScriptComponentRef, UnifiedScene};
use aether_player::scene_runtime::RuntimeState;
use std::path::PathBuf;

const HERO: &str = r#"
local m = { state = { frames = 0 } }
function m.on_start() aether.set_timer(10, false, "beep") end
function m.on_tick(dt)
    m.state.frames += 1
    aether.set_game_var("frames", m.state.frames)
    aether.translate(aether.self(), vector.create(0.1, 0, 0))
end
function m.on_event(name)
    if name == "beep" then
        aether.play_sound("chime")
        aether.set_game_var("beeped", true)
    end
end
return m
"#;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aether_player_scripts_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn authored_scene(dir: &std::path::Path) -> PathBuf {
    let mut scene = UnifiedScene::new("player_scripts");
    for (name, script) in [("hero", "hero.luau"), ("broken", "broken.luau")] {
        let id = scene.spawn(name);
        scene.get_mut(id).unwrap().script = Some(ScriptComponentRef {
            script_id: script.to_owned(),
            source_path: Some(script.to_owned()),
            ..ScriptComponentRef::default()
        });
    }
    let path = dir.join("level.aether");
    std::fs::write(&path, scene.to_aether_text()).unwrap();
    path
}

fn number(runtime: &RuntimeState, key: &str) -> f32 {
    match runtime.scene.game_vars.get(key) {
        Some(GameVarValue::Number(n)) => *n,
        Some(GameVarValue::Bool(b)) => f32::from(u8::from(*b)),
        other => panic!("game var {key} is {other:?}"),
    }
}

#[test]
fn attached_scripts_run_every_frame_in_the_player_and_survive_errors_and_edits() {
    let dir = temp_dir("run");
    std::fs::write(dir.join("hero.luau"), HERO).unwrap();
    std::fs::write(
        dir.join("broken.luau"),
        "return { on_tick = function()\n    error('this script is broken')\nend }",
    )
    .unwrap();
    let level = authored_scene(&dir);
    let mut runtime = RuntimeState::from_aether_file(&level).unwrap();
    runtime.sim_state.gameplay.reload_poll_ticks = 1;
    runtime.sim_state.gameplay.state.quiet_errors = true;
    // The script plays "chime": it must exist as a real clip (unknown names are errors, never a
    // substitute sound).
    runtime.audio.lock().unwrap().register_clip(aether_core::game_audio::clip::ClipData::from_mono(
        "chime",
        (0..48_000).map(|i| (i as f32 * 0.05).sin() * 0.3).collect(),
        48_000,
    ));
    let input = SimInput::default();

    let mut errors = 0;
    let mut ticked = 0;
    for _ in 0..60 {
        let report = runtime.step_with_input(1.0 / 60.0, &input).unwrap();
        errors += report.script_errors;
        ticked += report.luau_scripts_ticked;
    }
    assert_eq!(number(&runtime, "frames"), 60.0, "on_tick ran once per fixed frame");
    assert_eq!(number(&runtime, "beeped"), 1.0, "the timer event reached on_event");
    let hero = runtime.scene.entities.values().find(|e| e.name == "hero").unwrap();
    assert!((hero.transform.translation[0] - 6.0).abs() < 1e-3);
    assert_eq!(errors, 1, "the broken script reports once, then is parked");
    assert_eq!(ticked, 60 + 1, "hero every frame, broken only until it faulted");
    let diagnostics = runtime.script_diagnostics();
    assert_eq!(
        (diagnostics[0].source.as_str(), diagnostics[0].line),
        ("broken.luau", 2)
    );
    let one_shots = runtime.audio.lock().unwrap().voices.len();
    assert_eq!(one_shots, 1, "aether.play_sound starts a sound in the audio engine");

    // Edit the running script on disk: it reloads without restarting the player, state kept.
    std::fs::write(dir.join("hero.luau"), HERO.replace("0.1, 0, 0", "1.0, 0, 0")).unwrap();
    runtime.step_with_input(1.0 / 60.0, &input).unwrap();
    assert_eq!(number(&runtime, "frames"), 61.0);
    let hero = runtime.scene.entities.values().find(|e| e.name == "hero").unwrap();
    assert!((hero.transform.translation[0] - 7.0).abs() < 1e-3, "{:?}", hero.transform);
    let _ = std::fs::remove_dir_all(&dir);
}
