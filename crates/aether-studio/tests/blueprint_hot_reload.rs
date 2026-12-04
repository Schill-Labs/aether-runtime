use aether_core::scene::{LogicAction, LogicGraph, LogicNodeKind, LogicTrigger};
use aether_studio::{
    BackendPreference, BlueprintSubsystem, MockDialogBridge, PieSubsystem, StudioApp, StudioConfig,
    StudioTab, UiInputState,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_test_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "aether_studio_test_{name}_{}_{}",
        std::process::id(),
        nanos
    ));
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn blueprint_bidirectional_sync_sub100ms_hot_reload_and_pie_execution() {
    let dir = temp_test_dir("blueprint_hot_reload");
    let cfg = StudioConfig {
        width: 1280,
        height: 720,
        backend: BackendPreference::Auto,
        workspace_dir: dir.clone(),
        offline: true,
        ..Default::default()
    };
    let mut app = StudioApp::new_with_paths(
        cfg,
        dir.join("vault.json"),
        dir.join("cache"),
        Arc::new(MockDialogBridge::new()),
    )
    .expect("create StudioApp");
    app.viewport
        .open_offscreen(&app.config)
        .expect("open offscreen");

    app.active_tab = StudioTab::BlueprintGraph;
    let _ = app
        .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("step blueprint tab frame");

    // 1. Visual LogicGraph -> clean code transpilation + node addition
    {
        let mut bp_state = app.blueprint.clone();
        let bp = app
            .subsystem_mut::<BlueprintSubsystem>()
            .expect("BlueprintSubsystem");
        assert!(!bp_state.source_buffer.trim().is_empty());

        let tail = bp.graph.nodes.last().map(|n| n.id);
        let new_id = bp
            .add_node_and_sync(
                LogicNodeKind::EmitEvent("bp_node_added".to_string()),
                tail,
                None,
                &mut bp_state,
            )
            .expect("add node and sync");
        assert!(new_id > 0);
        assert!(bp_state.source_buffer.contains("bp_node_added"));
        assert!(bp_state.last_compile_ms < 100.0);

        // Clean code -> LogicGraph round-trip check
        let parsed_graph =
            LogicGraph::from_script_source(&bp_state.source_buffer).expect("round-trip parse");
        assert!(parsed_graph.nodes.len() >= 4);
        app.blueprint = bp_state;
    }

    // 2. Live ScriptVm <100 ms hot-reload preserving live runtime vars
    {
        let mut bp_state = app.blueprint.clone();
        let bp = app
            .subsystem_mut::<BlueprintSubsystem>()
            .expect("BlueprintSubsystem");
        let _ = bp
            .execute_trigger(&LogicTrigger::BeginPlay)
            .expect("initial BeginPlay");

        // Inject runtime VM state that must survive hot-reload
        if let Some(compiled) = &mut bp.compiled {
            compiled.vm.vars.insert("live_hp".to_string(), 88.5);
        }

        bp_state.source_buffer = r#"
on begin_play {
    emit_event("hot_reloaded_ping");
    play_sound("chime");
}
on tick {
    set_transform(0, 0.0, 0.0, 0.0);
}
"#
        .to_string();
        let report = bp
            .compile_and_hot_reload(&mut bp_state)
            .expect("hot reload valid source");
        assert!(
            report.compile_us < 100_000,
            "hot-reload compile took {} us (>= 100 ms)",
            report.compile_us
        );
        assert!(bp_state.last_compile_ms < 100.0);
        assert!(bp_state.last_diagnostics.is_empty());

        let compiled = bp.compiled.as_ref().expect("compiled present");
        assert_eq!(
            compiled.vm.vars.get("live_hp"),
            Some(&88.5),
            "ScriptVm::hot_reload must preserve live vm.vars"
        );

        let actions = bp
            .execute_trigger(&LogicTrigger::BeginPlay)
            .expect("run hot-reloaded BeginPlay");
        assert!(actions
            .iter()
            .any(|a| matches!(a, LogicAction::EmitEvent(ev) if ev == "hot_reloaded_ping")));
        app.blueprint = bp_state;
    }

    // 3. Partial graph lowering (e.g., `while` loop) still hot-reloads bytecode <100 ms with diagnostic note
    {
        let mut bp_state = app.blueprint.clone();
        let bp = app
            .subsystem_mut::<BlueprintSubsystem>()
            .expect("BlueprintSubsystem");
        bp_state.source_buffer = r#"
var count = 0;
on begin_play {
    while count < 3 {
        count = count + 1;
    }
    emit_event("while_loop_ok");
}
"#
        .to_string();
        let report = bp
            .compile_and_hot_reload(&mut bp_state)
            .expect("bytecode hot reload with while loop");
        assert!(report.compile_us < 100_000);
        assert!(
            !bp_state.last_diagnostics.is_empty(),
            "while loop should emit non-fatal graph lowering note"
        );
        let actions = bp
            .execute_trigger(&LogicTrigger::BeginPlay)
            .expect("run while-loop script BeginPlay");
        assert!(actions
            .iter()
            .any(|a| matches!(a, LogicAction::EmitEvent(ev) if ev == "while_loop_ok")));
        app.blueprint = bp_state;
    }

    // 4. Syntax error populates diagnostics and leaves previous valid CompiledScript intact
    {
        let mut bp_state = app.blueprint.clone();
        let bp = app
            .subsystem_mut::<BlueprintSubsystem>()
            .expect("BlueprintSubsystem");
        bp_state.source_buffer = "on begin_play { ??? broken".to_string();
        assert!(bp.compile_and_hot_reload(&mut bp_state).is_err());
        assert!(!bp_state.last_diagnostics.is_empty());
        // Previous valid bytecode still executes cleanly
        let actions = bp
            .execute_trigger(&LogicTrigger::BeginPlay)
            .expect("previous valid script remains runnable");
        assert!(actions
            .iter()
            .any(|a| matches!(a, LogicAction::EmitEvent(ev) if ev == "while_loop_ok")));
    }

    // 5. Wire compiled blueprint into PIE BeginPlay execution
    {
        let mut bp_state = app.blueprint.clone();
        bp_state.source_buffer = r#"
on begin_play {
    emit_event("pie_bp_ping");
}
"#
        .to_string();
        let bp = app
            .subsystem_mut::<BlueprintSubsystem>()
            .expect("BlueprintSubsystem");
        bp.compile_and_hot_reload(&mut bp_state)
            .expect("compile clean PIE script");
        app.blueprint = bp_state;
    }

    app.enter_pie().expect("enter PIE with blueprint");
    let _ = app
        .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("step PIE frame");
    {
        let pie_sub = app.subsystem::<PieSubsystem>().expect("PieSubsystem");
        assert!(
            pie_sub
                .telemetry
                .script_events
                .iter()
                .any(|ev| ev == "pie_bp_ping"),
            "PIE must execute compiled blueprint BeginPlay trigger"
        );
    }
    app.exit_pie().expect("exit PIE");

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}
