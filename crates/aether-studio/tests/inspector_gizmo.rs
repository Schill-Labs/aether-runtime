use aether_core::world_doc::{LightKind, MaterialShaderModel, MeshRef};
use aether_render::{GizmoAxis, GizmoMode, RenderBackend};
use aether_studio::{
    euler_deg_to_quat, quat_to_euler_deg, BackendPreference, MockDialogBridge, PrimitiveKind,
    StudioApp, StudioConfig, UiInputState,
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

/// Scroll the details panel until the row shows, then click it.
fn click_details(app: &mut StudioApp, id: &str) {
    app.details.scroll = 0;
    app.step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("frame");
    let mut scroll = 0;
    let rect = loop {
        if let Some(r) = app.ui.hit_regions.iter().find(|r| r.id == id) {
            break r.rect;
        }
        scroll += 4;
        assert!(scroll < 400, "details row {id} never shows");
        app.details.scroll = scroll;
        app.step_headless_frame(UiInputState::default(), 1.0 / 60.0)
            .expect("frame");
    };
    app.step_headless_frame(
        UiInputState {
            mouse_x: rect.x + 5.0,
            mouse_y: rect.y + 5.0,
            left_clicked: true,
            left_down: true,
            ..Default::default()
        },
        1.0 / 60.0,
    )
    .unwrap_or_else(|e| panic!("click {id}: {e}"));
}

fn type_into_details(app: &mut StudioApp, id: &str, text: &str) {
    click_details(app, id);
    app.step_headless_frame(
        UiInputState {
            typed_chars: text.chars().collect(),
            enter: true,
            ..Default::default()
        },
        1.0 / 60.0,
    )
    .expect("type a value");
    assert_eq!(app.details.error, None, "{id} = {text}");
}

#[test]
fn inspector_sync_gpu_picking_and_gizmo_transactions() {
    let dir = temp_test_dir("inspector_gizmo");
    let cfg = StudioConfig {
        width: 640,
        height: 480,
        backend: BackendPreference::Dx12,
        workspace_dir: dir.clone(),
        offline: true,
        open_panels: vec!["all".to_string()],
        ..Default::default()
    };
    let mut app = StudioApp::new_with_paths(
        cfg,
        dir.join("vault.json"),
        dir.join("cache"),
        Arc::new(MockDialogBridge::new()),
    )
    .expect("create StudioApp");

    // Initialize hardware GPU offscreen renderer
    app.viewport
        .open_offscreen(&app.config)
        .expect("open offscreen GPU renderer");

    let root = app.host.unified().root_entity_id;
    // Clear starter scene objects except root and place two clearly separated cubes
    let existing: Vec<_> = app
        .host
        .unified()
        .scene
        .entities
        .keys()
        .copied()
        .filter(|&id| id != root)
        .collect();
    for eid in existing {
        app.host.unified_mut().scene.delete(eid);
    }

    let left_id = app
        .outliner
        .spawn_primitive(&mut app.host, PrimitiveKind::Cube, Some(root))
        .expect("spawn left cube");
    let right_id = app
        .outliner
        .spawn_primitive(&mut app.host, PrimitiveKind::Cube, Some(root))
        .expect("spawn right cube");
    let light_id = app
        .outliner
        .spawn_primitive(&mut app.host, PrimitiveKind::PointLight, Some(root))
        .expect("spawn light");

    app.inspector
        .set_entity_translation(&mut app.host, left_id, [-2.2, 0.0, 0.0])
        .expect("position left cube");
    app.inspector
        .set_entity_scale(&mut app.host, left_id, [1.5, 1.5, 1.5])
        .expect("scale left cube");
    app.inspector
        .set_entity_translation(&mut app.host, right_id, [2.2, 0.0, 0.0])
        .expect("position right cube");
    app.inspector
        .set_entity_scale(&mut app.host, right_id, [1.5, 1.5, 1.5])
        .expect("scale right cube");

    // Live material + light inspector edits synced 1:1 to UnifiedScene & GPU
    app.inspector
        .edit_entity_material(&mut app.host, left_id, |m| {
            m.shader_model = MaterialShaderModel::Clearcoat;
            m.base_color = [0.9, 0.2, 0.1, 1.0];
            m.metallic = 0.75;
            m.roughness = 0.18;
            m.clearcoat = 0.85;
        })
        .expect("edit left material");
    app.inspector
        .edit_entity_light(&mut app.host, light_id, |l| {
            l.kind = LightKind::Spot;
            l.color = [0.8, 0.9, 1.0];
            l.intensity = 24.0;
            l.radius = 20.0;
            l.cast_shadows = true;
        })
        .expect("edit light");

    // Frame camera straight on Z looking at origin
    app.viewport.camera.target = [0.0, 0.0, 0.0];
    app.viewport.camera.yaw_rad = 0.0;
    app.viewport.camera.pitch_rad = 0.0;
    app.viewport.camera.distance = 8.0;
    app.mark_camera_dirty();

    let frame = app
        .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("step headless GPU frame");
    assert!(frame.gpu_synced);

    // Verify GPU picking hits distinct EntityIds when hardware GPU backend is active
    let backend = app
        .viewport
        .active_renderer_mut()
        .map(|r| r.backend())
        .unwrap_or(RenderBackend::Stub);
    if backend == RenderBackend::Wgpu {
        let (w, h) = app.viewport.current_size;
        let renderer = app.viewport.active_renderer_mut().unwrap();
        let mut hit_left = None;
        let mut hit_right = None;
        let mut left_px = None;
        let mut right_px = None;
        // Scan a small band around projected left/right screen regions inside layout.viewport
        let vp = frame.layout.viewport;
        let y_lo = (h / 2).saturating_sub(20).max(vp.y as u32 + 2);
        let y_hi = (h / 2 + 20).min(vp.bottom() as u32 - 2);
        for py in y_lo..=y_hi {
            for px in (vp.x as u32 + 2)..(w / 2 - 20) {
                if let Some(id) = renderer.pick_object_id(px, py) {
                    if id == left_id.0 {
                        hit_left = Some(id);
                        left_px = Some((px, py));
                        break;
                    }
                }
            }
            if hit_left.is_some() {
                break;
            }
        }
        for py in y_lo..=y_hi {
            for px in (w / 2 + 20)..(vp.right() as u32 - 2) {
                if let Some(id) = renderer.pick_object_id(px, py) {
                    if id == right_id.0 {
                        hit_right = Some(id);
                        right_px = Some((px, py));
                        break;
                    }
                }
            }
            if hit_right.is_some() {
                break;
            }
        }
        assert_eq!(hit_left, Some(left_id.0), "GPU pick should hit left cube");
        assert_eq!(hit_right, Some(right_id.0), "GPU pick should hit right cube");
        assert_eq!(renderer.pick_object_id(w / 2, 10), None, "sky should return None");

        // Exercise StudioApp::handle_viewport_left_down + Shift+click multi-select
        app.outliner.select_single(&mut app.host, None);
        let (lx, ly) = left_px.unwrap();
        let (rx, ry) = right_px.unwrap();
        let picked_l = app
            .handle_viewport_left_down(lx as f32, ly as f32, false)
            .expect("viewport click left");
        assert_eq!(picked_l, Some(left_id));
        let picked_r = app
            .handle_viewport_left_down(rx as f32, ry as f32, true)
            .expect("viewport shift-click right");
        assert_eq!(picked_r, Some(right_id));
        assert_eq!(app.outliner.selection.len(), 2);
        assert_eq!(app.outliner.primary_selection, Some(right_id));
    }

    // Exercise 3D Move/Rotate/Scale/Snap gizmo drag + Undo/Redo + Esc rollback
    app.outliner.select_single(&mut app.host, Some(left_id));
    app.gizmo.set_mode(GizmoMode::Translate);
    app.gizmo.snap_enabled = true;
    app.gizmo.translate_snap = 0.5;
    app.sync_gpu().expect("sync gizmo state");
    assert!(app
        .viewport
        .active_renderer_mut()
        .unwrap()
        .gizmo_state()
        .is_some());

    let cam = app.viewport.camera.to_render_camera();
    let orig_t = app.host.unified().scene.get(left_id).unwrap().transform;
    let axis = app
        .gizmo
        .begin_drag_on_axis(&mut app.host, &cam, left_id, GizmoAxis::X, [220.0, 240.0], (640, 480))
        .expect("begin translate drag");
    assert_eq!(axis, GizmoAxis::X);
    app.gizmo
        .update_drag(&mut app.host, &cam, 320.0, 240.0, 640, 480)
        .expect("update translate drag");
    app.gizmo.end_drag(&mut app.host).expect("commit translate drag");
    let moved_t = app.host.unified().scene.get(left_id).unwrap().transform;
    assert_ne!(moved_t.translation[0], orig_t.translation[0]);
    // Snapped to 0.5 increments
    let rem = (moved_t.translation[0] * 2.0).fract().abs();
    assert!(rem < 1e-4 || (1.0 - rem) < 1e-4, "expected 0.5 snap, got {}", moved_t.translation[0]);

    // Undo restores pre-drag transform; Redo re-applies
    assert!(app.undo().expect("undo gizmo move"));
    assert!(
        (app.host.unified().scene.get(left_id).unwrap().transform.translation[0] - orig_t.translation[0]).abs() < 1e-4
    );
    assert!(app.redo().expect("redo gizmo move"));
    assert!(
        (app.host.unified().scene.get(left_id).unwrap().transform.translation[0] - moved_t.translation[0]).abs() < 1e-4
    );

    // Rotate + Esc rollback cancels mid-drag without modifying scene
    app.gizmo.set_mode(GizmoMode::Rotate);
    let pre_rot = app.host.unified().scene.get(left_id).unwrap().transform;
    app.gizmo
        .begin_drag_on_axis(&mut app.host, &cam, left_id, GizmoAxis::Y, [220.0, 240.0], (640, 480))
        .expect("begin rotate drag");
    app.gizmo
        .update_drag(&mut app.host, &cam, 310.0, 210.0, 640, 480)
        .expect("update rotate drag");
    app.gizmo.cancel_drag_esc(&mut app.host).expect("Esc rollback");
    let post_esc = app.host.unified().scene.get(left_id).unwrap().transform;
    assert_eq!(post_esc, pre_rot);

    // Scale gizmo transaction
    app.gizmo.set_mode(GizmoMode::Scale);
    app.gizmo
        .begin_drag_on_axis(&mut app.host, &cam, left_id, GizmoAxis::XYZ, [220.0, 240.0], (640, 480))
        .expect("begin scale drag");
    app.gizmo
        .update_drag(&mut app.host, &cam, 340.0, 200.0, 640, 480)
        .expect("update scale drag");
    app.gizmo.end_drag(&mut app.host).expect("commit scale drag");
    let scaled_t = app.host.unified().scene.get(left_id).unwrap().transform;
    assert!(scaled_t.scale[0] > pre_rot.scale[0]);
    let _ = MeshRef::default();

    // Multi-select batch material buttons (metal_toggle, rough_step, model_cycle) preserve unedited fields
    app.inspector
        .edit_entity_material(&mut app.host, left_id, |m| {
            m.shader_model = MaterialShaderModel::StandardPbr;
            m.base_color = [1.0, 0.0, 0.0, 1.0];
            m.metallic = 0.0;
            m.roughness = 0.2;
        })
        .expect("init left mat");
    app.inspector
        .edit_entity_material(&mut app.host, right_id, |m| {
            m.shader_model = MaterialShaderModel::StandardPbr;
            m.base_color = [0.0, 0.0, 1.0, 1.0];
            m.metallic = 0.2;
            m.roughness = 0.4;
        })
        .expect("init right mat");

    app.outliner.select_single(&mut app.host, Some(left_id));
    app.outliner.toggle_multi_select(&mut app.host, right_id);
    assert_eq!(app.outliner.selection.len(), 2);

    type_into_details(&mut app, "details.field.material.metallic", "1");
    {
        let lm_id = app.host.unified().scene.get(left_id).unwrap().material.unwrap();
        let rm_id = app.host.unified().scene.get(right_id).unwrap().material.unwrap();
        let lm = app.host.unified().scene.materials.get(&lm_id).unwrap();
        let rm = app.host.unified().scene.materials.get(&rm_id).unwrap();
        assert!((lm.metallic - 1.0).abs() < 1e-4 && (rm.metallic - 1.0).abs() < 1e-4);
        assert_eq!(lm.base_color, [1.0, 0.0, 0.0, 1.0], "left base_color must be preserved on a metallic edit");
        assert_eq!(rm.base_color, [0.0, 0.0, 1.0, 1.0], "right base_color must be preserved on a metallic edit");
        assert!((lm.roughness - 0.2).abs() < 1e-4, "left roughness must be preserved on a metallic edit");
    }

    type_into_details(&mut app, "details.field.material.roughness", "0.65");
    // An enum field opens a dropdown; picking an option sets it (Clearcoat is the sixth).
    click_details(&mut app, "details.field.material.shader_model");
    click_details(&mut app, "details.option.material.shader_model.5");

    let lm_id = app.host.unified().scene.get(left_id).unwrap().material.unwrap();
    let rm_id = app.host.unified().scene.get(right_id).unwrap().material.unwrap();
    let lm = app.host.unified().scene.materials.get(&lm_id).unwrap();
    let rm = app.host.unified().scene.materials.get(&rm_id).unwrap();
    assert!((lm.metallic - 1.0).abs() < 1e-4 && (rm.metallic - 1.0).abs() < 1e-4);
    assert!((lm.roughness - 0.65).abs() < 1e-4 && (rm.roughness - 0.65).abs() < 1e-4);
    assert_eq!(lm.base_color, [1.0, 0.0, 0.0, 1.0], "left base_color must be preserved");
    assert_eq!(rm.base_color, [0.0, 0.0, 1.0, 1.0], "right base_color must be preserved");
    assert_eq!(lm.shader_model, MaterialShaderModel::Clearcoat);
    assert_eq!(rm.shader_model, MaterialShaderModel::Clearcoat);

    // Zero-quaternion Rotate gizmo & quat_to_euler_deg / euler_deg_to_quat safety (no NaN, no panic)
    let zero_euler = quat_to_euler_deg([0.0, 0.0, 0.0, 0.0]);
    assert!(zero_euler.iter().all(|v| v.is_finite()));
    let nan_euler = quat_to_euler_deg([f32::NAN, 0.0, 0.0, 0.0]);
    assert!(nan_euler.iter().all(|v| v.is_finite()));
    let nan_quat = euler_deg_to_quat([f32::NAN, 0.0, 0.0]);
    assert!(nan_quat.iter().all(|v| v.is_finite()));

    app.inspector
        .set_entity_transform(
            &mut app.host,
            left_id,
            aether_core::world_doc::Transform {
                rotation: [0.0, 0.0, 0.0, 0.0],
                ..Default::default()
            },
        )
        .expect("set zero-quat transform");
    app.gizmo.set_mode(GizmoMode::Rotate);
    app.gizmo
        .begin_drag_on_axis(&mut app.host, &cam, left_id, GizmoAxis::Y, [220.0, 240.0], (640, 480))
        .expect("begin zero-quat rotate drag");
    app.gizmo
        .update_drag(&mut app.host, &cam, 280.0, 220.0, 640, 480)
        .expect("update zero-quat rotate drag");
    app.gizmo.end_drag(&mut app.host).expect("end zero-quat rotate drag");
    let rot_after = app.host.unified().scene.get(left_id).unwrap().transform.rotation;
    assert!(rot_after.iter().all(|v| v.is_finite()));
    let len_sq: f32 = rot_after.iter().map(|v| v * v).sum();
    assert!((len_sq - 1.0).abs() < 1e-3, "expected unit quaternion, got {rot_after:?}");

    // Double begin_drag_on_axis must never leak an open transaction
    let t_before_double = app.host.unified().scene.get(left_id).unwrap().transform;
    app.gizmo.set_mode(GizmoMode::Translate);
    app.gizmo
        .begin_drag_on_axis(&mut app.host, &cam, left_id, GizmoAxis::X, [220.0, 240.0], (640, 480))
        .expect("first begin_drag_on_axis");
    app.gizmo
        .update_drag(&mut app.host, &cam, 260.0, 240.0, 640, 480)
        .expect("first update_drag");
    app.gizmo
        .begin_drag_on_axis(&mut app.host, &cam, left_id, GizmoAxis::Y, [220.0, 240.0], (640, 480))
        .expect("second begin_drag_on_axis");
    app.gizmo
        .update_drag(&mut app.host, &cam, 220.0, 200.0, 640, 480)
        .expect("second update_drag");
    app.gizmo.end_drag(&mut app.host).expect("end_drag after double begin");
    assert_eq!(app.host.unified().scene.active_tx_depth(), 0);
    assert!(app.undo().expect("undo after double begin_drag"));
    assert_eq!(
        app.host.unified().scene.get(left_id).unwrap().transform,
        t_before_double
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}
