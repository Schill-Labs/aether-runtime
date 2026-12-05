use aether_render::{DiagnosticMode, GizmoMode};
use aether_studio::{
    BackendPreference, MockDialogBridge, PresentModePreference, StudioApp, StudioConfig, StudioTab,
    UiInputState,
};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;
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
fn rtx5060ti_dx12_and_vulkan_4k_swapchain_picking_gizmos_diagnostics_and_tabs() {
    let dir = temp_test_dir("rtx5060ti_e2e");

    for (backend_pref, present_pref) in [
        (BackendPreference::Dx12, PresentModePreference::Immediate),
        (BackendPreference::Vulkan, PresentModePreference::Mailbox),
        (BackendPreference::Dx12, PresentModePreference::Fifo),
    ] {
        let sub_dir = dir.join(format!("{}_{}", backend_pref.label(), present_pref.as_str()));
        std::fs::create_dir_all(&sub_dir).expect("create sub_dir");

        let cfg = StudioConfig {
            width: 3840,
            height: 2160,
            backend: backend_pref,
            present_mode: present_pref,
            fps_cap: 240,
            workspace_dir: sub_dir.clone(),
            offline: true,
            ..Default::default()
        };
        let mut app = StudioApp::new_with_paths(
            cfg,
            sub_dir.join("vault.json"),
            sub_dir.join("cache"),
            Arc::new(MockDialogBridge::new()),
        )
        .expect("StudioApp::new_with_paths");

        let neg = app
            .viewport
            .open_primary_window(&app.config, false, Some(app.drop_queue.clone()))
            .expect("open 4K swapchain")
            .clone();
        assert_eq!(neg.target_extent[0], 3840);
        assert!(
            (2000..=2160).contains(&neg.target_extent[1]),
            "4K primary height (OS work-area clamped) out of range: {:?}",
            neg.target_extent
        );
        assert!(!neg.supported_present_modes.is_empty());
        assert_eq!(neg.primary_surface_present_mode, neg.negotiated_present_mode);
        assert_eq!(
            format!(
                "{:?}",
                app.viewport
                    .surface_renderer
                    .as_ref()
                    .expect("surface_renderer")
                    .present_mode()
            ),
            neg.negotiated_present_mode
        );

        app.sync_gpu().expect("initial 4K sync_gpu");

        // Verify bindless & frame stats on RTX 5060 Ti
        {
            let r = app
                .viewport
                .active_renderer_mut()
                .expect("active renderer");
            let fs = r.frame_stats();
            assert!(fs.gpu, "expected hardware GPU renderer for {backend_pref:?}");
            assert!(r.is_bindless_active(), "expected bindless active on RTX 5060 Ti");
            assert!(fs.instances >= 2);
        }

        // Verify all 5 diagnostic capture modes on the 4K renderer
        let cam = app.viewport.camera.to_render_camera();
        {
            let r = app
                .viewport
                .active_renderer_mut()
                .expect("active renderer");
            for mode in [
                DiagnosticMode::Beauty,
                DiagnosticMode::Albedo,
                DiagnosticMode::LightingHeatmap,
                DiagnosticMode::Depth,
                DiagnosticMode::Wireframe,
            ] {
                let cap = r
                    .try_capture_diagnostic(mode, cam.into())
                    .unwrap_or_else(|e| panic!("try_capture_diagnostic {mode:?} failed: {e}"));
                assert!(cap.width > 0 && cap.height > 0);
                assert_eq!(cap.pixels.len(), (cap.width as usize) * (cap.height as usize) * 4);
            }
        }

        // Verify GPU Object-ID picking + gizmo + Undo/Redo on 4K primary renderer
        let hero_id = app
            .host
            .unified()
            .scene
            .entities
            .values()
            .find(|e| e.name == "HeroCube")
            .expect("HeroCube")
            .id;
        app.viewport.camera.focus_on_point([0.0, 0.5, 0.0], 1.2);
        app.mark_camera_dirty();
        app.sync_gpu().expect("sync focused camera");

        let layout = app.layout_for(3840, 2160);
        let vp = layout.viewport;
        let picked = app
            .handle_viewport_left_down(vp.x + vp.w * 0.5, vp.y + vp.h * 0.5, false)
            .expect("pick at center");
        assert!(
            picked.is_some() || app.outliner.primary_selection == Some(hero_id),
            "picking or selection must target valid entity"
        );
        // The larger viewport puts the gizmo under the click, which starts a drag; end it.
        if app.gizmo.dragging {
            app.gizmo
                .cancel_drag_esc(&mut app.host)
                .expect("cancel gizmo drag");
        }

        app.gizmo.set_mode(GizmoMode::Translate);
        let before_tx = app.host.unified().scene.get(hero_id).unwrap().transform.translation;
        app.inspector
            .set_entity_translation(
                &mut app.host,
                hero_id,
                [before_tx[0] + 1.25, before_tx[1], before_tx[2]],
            )
            .expect("edit transform");
        assert!(app.undo().expect("undo"));
        let after_undo = app.host.unified().scene.get(hero_id).unwrap().transform.translation;
        assert!((after_undo[0] - before_tx[0]).abs() < 1e-5);
        assert!(app.redo().expect("redo"));

        // Step headless UI frames across all 5 StudioTab::ALL tabs on the 4K swapchain
        let (cur_w, cur_h) = app.viewport.current_size;
        for &tab in &StudioTab::ALL {
            app.active_tab = tab;
            let report = app
                .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
                .unwrap_or_else(|e| panic!("step_headless_frame 4K tab {tab:?}: {e}"));
            assert_eq!(report.width, cur_w);
            assert_eq!(report.height, cur_h);
        }

        drop(app);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_binary_smoke_test_and_headless_ui_test_dx12_vulkan_4k() {
    let bin = env!("CARGO_BIN_EXE_aether-studio");

    // 1. DX12 4K --smoke-test
    let out_dx12 = Command::new(bin)
        .args([
            "--dx12",
            "--width",
            "3840",
            "--height",
            "2160",
            "--present-mode",
            "immediate",
            "--smoke-test",
        ])
        .output()
        .expect("spawn aether-studio --dx12 --smoke-test");
    assert!(
        out_dx12.status.success(),
        "dx12 smoke test failed: {}",
        String::from_utf8_lossy(&out_dx12.stderr)
    );
    let dx12_json: Value = serde_json::from_slice(&out_dx12.stdout).expect("parse dx12 JSON");
    assert_eq!(dx12_json["ok"].as_bool(), Some(true));
    assert_eq!(dx12_json["width"].as_u64(), Some(3840));
    assert_eq!(dx12_json["height"].as_u64(), Some(2160));
    assert_eq!(dx12_json["present_mode_requested"].as_str(), Some("Immediate"));
    assert!(dx12_json["subsystems_registered"].as_u64().unwrap_or(0) >= 4);

    // 2. Vulkan 4K --smoke-test
    let out_vk = Command::new(bin)
        .args([
            "--vulkan",
            "--width",
            "3840",
            "--height",
            "2160",
            "--present-mode",
            "mailbox",
            "--smoke-test",
        ])
        .output()
        .expect("spawn aether-studio --vulkan --smoke-test");
    assert!(
        out_vk.status.success(),
        "vulkan smoke test failed: {}",
        String::from_utf8_lossy(&out_vk.stderr)
    );
    let vk_json: Value = serde_json::from_slice(&out_vk.stdout).expect("parse vulkan JSON");
    assert_eq!(vk_json["ok"].as_bool(), Some(true));
    assert_eq!(vk_json["width"].as_u64(), Some(3840));
    assert_eq!(vk_json["height"].as_u64(), Some(2160));
    assert_eq!(vk_json["present_mode_requested"].as_str(), Some("Mailbox"));
    assert!(vk_json["subsystems_registered"].as_u64().unwrap_or(0) >= 4);

    // 3. --headless-ui-test
    let out_ui = Command::new(bin)
        .args(["--headless-ui-test"])
        .output()
        .expect("spawn aether-studio --headless-ui-test");
    assert!(
        out_ui.status.success(),
        "headless-ui-test failed: {}",
        String::from_utf8_lossy(&out_ui.stderr)
    );
    let ui_json: Value = serde_json::from_slice(&out_ui.stdout).expect("parse headless-ui JSON");
    assert_eq!(ui_json["ok"].as_bool(), Some(true));
    assert_eq!(
        ui_json["tabs_verified"].as_array().map(Vec::len),
        Some(5)
    );
    assert!(
        ui_json["subsystems_verified"]
            .as_array()
            .is_some_and(|a| a.len() >= 4)
    );
}
