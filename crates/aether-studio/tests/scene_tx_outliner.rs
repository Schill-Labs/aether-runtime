use aether_core::world_doc::{EntityId, MaterialShaderModel, Transform};
use aether_studio::{
    BackendPreference, MockDialogBridge, PrimitiveKind, StudioApp, StudioConfig,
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

fn new_test_app(dir: &std::path::Path) -> StudioApp {
    let cfg = StudioConfig {
        width: 1280,
        height: 720,
        backend: BackendPreference::Auto,
        workspace_dir: dir.to_path_buf(),
        offline: true,
        ..Default::default()
    };
    let dialogs = Arc::new(MockDialogBridge::new());
    StudioApp::new_with_paths(cfg, dir.join("vault.json"), dir.join("cache"), dialogs)
        .expect("StudioApp::new_with_paths")
}

#[test]
fn outliner_tree_reparent_cycle_rejection_prefabs_and_roundtrip() {
    let dir = temp_test_dir("scene_tx_outliner");
    let mut app = new_test_app(&dir);
    let root = app.host.unified().root_entity_id;

    // 0. Empty undo/redo stack must return Ok(false) without mutating revision
    assert!(!app.undo().expect("undo on empty stack"));
    assert!(!app.redo().expect("redo on empty stack"));

    // 1. Spawn hierarchy: ParentCube -> ChildSphere
    let parent_id = app
        .outliner
        .spawn_primitive(&mut app.host, PrimitiveKind::Cube, Some(root))
        .expect("spawn parent cube");
    let child_id = app
        .outliner
        .spawn_primitive(&mut app.host, PrimitiveKind::Sphere, Some(parent_id))
        .expect("spawn child sphere");
    let light_id = app
        .outliner
        .spawn_primitive(&mut app.host, PrimitiveKind::PointLight, Some(root))
        .expect("spawn point light");

    // Verify tree flattening, depth, collapse, and filter
    let rows = app.outliner.build_rows(&app.host.unified().scene);
    let parent_row = rows.iter().find(|r| r.id == parent_id).expect("parent row");
    let child_row = rows.iter().find(|r| r.id == child_id).expect("child row");
    assert_eq!(child_row.depth, parent_row.depth + 1);
    assert!(parent_row.has_children);

    assert!(app.outliner.toggle_collapse(parent_id));
    let collapsed_rows = app.outliner.build_rows(&app.host.unified().scene);
    assert!(collapsed_rows.iter().all(|r| r.id != child_id));
    assert!(!app.outliner.toggle_collapse(parent_id));

    app.outliner.filter = "Sphere".to_string();
    let filtered = app.outliner.build_rows(&app.host.unified().scene);
    assert!(filtered.iter().any(|r| r.id == child_id));
    assert!(filtered.iter().all(|r| r.id != parent_id));
    app.outliner.filter.clear();

    // 2. Cycle-safe reparenting: self-parent & parenting under descendant must be rejected
    assert!(!app
        .outliner
        .reparent_entity(&mut app.host, parent_id, Some(parent_id))
        .expect("self reparent call"));
    assert!(!app
        .outliner
        .reparent_entity(&mut app.host, parent_id, Some(child_id))
        .expect("cycle reparent call"));
    assert_eq!(
        app.host.unified().scene.get(parent_id).unwrap().parent,
        Some(root)
    );

    // Valid reparenting moves child under root and back
    assert!(app
        .outliner
        .reparent_entity(&mut app.host, child_id, Some(root))
        .expect("reparent to root"));
    assert_eq!(
        app.host.unified().scene.get(child_id).unwrap().parent,
        Some(root)
    );
    assert!(app.undo().expect("undo reparent"));
    assert_eq!(
        app.host.unified().scene.get(child_id).unwrap().parent,
        Some(parent_id)
    );
    assert!(app.redo().expect("redo reparent"));
    assert_eq!(
        app.host.unified().scene.get(child_id).unwrap().parent,
        Some(root)
    );

    // 3. Visibility toggle + undo
    let vis_after = app
        .outliner
        .toggle_visibility(&mut app.host, light_id)
        .expect("toggle visibility");
    assert!(!vis_after);
    assert!(!app.host.unified().scene.get(light_id).unwrap().visible);
    assert!(app.undo().expect("undo visibility"));
    assert!(app.host.unified().scene.get(light_id).unwrap().visible);

    // 4. Multi-select, batch multi-edit transaction, and Prefab creation/instantiation
    app.outliner.select_single(&mut app.host, Some(parent_id));
    app.outliner.toggle_multi_select(&mut app.host, child_id);
    assert_eq!(app.outliner.selection.len(), 2);

    let p_before = app.host.unified().scene.get(parent_id).unwrap().transform.translation;
    let c_before = app.host.unified().scene.get(child_id).unwrap().transform.translation;
    let edited = app
        .inspector
        .apply_batch_translation_delta(&mut app.host, &app.outliner.selection, [2.0, 1.5, -1.0])
        .expect("batch translate");
    assert_eq!(edited, 2);
    assert!(
        (app.host.unified().scene.get(parent_id).unwrap().transform.translation[0] - (p_before[0] + 2.0)).abs() < 1e-4
    );
    assert!(
        (app.host.unified().scene.get(child_id).unwrap().transform.translation[1] - (c_before[1] + 1.5)).abs() < 1e-4
    );

    let mat_edited = app
        .inspector
        .apply_batch_material_edit(
            &mut app.host,
            &app.outliner.selection,
            [0.1, 0.8, 0.9, 1.0],
            0.9,
            0.15,
        )
        .expect("batch material");
    assert_eq!(mat_edited, 2);

    // Create PrefabDef and instantiate it
    let prefab_name = app
        .outliner
        .create_prefab_from_selection(&mut app.host, "TwinSet")
        .expect("create prefab");
    let spawned = app
        .outliner
        .instantiate_prefab(
            &mut app.host,
            &prefab_name,
            Some(Transform {
                translation: [10.0, 0.0, 10.0],
                ..Default::default()
            }),
        )
        .expect("instantiate prefab");
    assert_eq!(spawned.len(), 2);

    // 5. Nested begin_tx / commit / rollback verification
    let outer_tx = app.host.begin_tx("outer_edit").expect("outer tx");
    let count_before_inner = app.host.unified().scene.len();
    let inner_tx = app.host.begin_tx("inner_edit").expect("inner tx");
    let temp_eid = app.host.unified_mut().scene.spawn("EphemeralNode");
    assert_eq!(app.host.unified().scene.len(), count_before_inner + 1);
    app.host.rollback_tx(inner_tx).expect("rollback inner");
    assert!(app.host.unified().scene.get(temp_eid).is_none());
    let kept_eid = app.host.unified_mut().scene.spawn("CommittedNode");
    if let Some(m) = app.host.unified().scene.get(parent_id).and_then(|e| e.material) {
        if let Some(mat) = app.host.unified_mut().scene.materials.get_mut(&m) {
            mat.shader_model = MaterialShaderModel::Clearcoat;
        }
    }
    app.host.commit_tx(outer_tx).expect("commit outer");
    assert!(app.host.unified().scene.get(kept_eid).is_some());

    // 6. Duplicate subtree preserves parent-child links & Delete
    let sub_parent = app
        .outliner
        .spawn_primitive(&mut app.host, PrimitiveKind::Cube, Some(root))
        .expect("spawn subtree parent");
    let sub_child = app
        .outliner
        .spawn_primitive(&mut app.host, PrimitiveKind::Sphere, Some(sub_parent))
        .expect("spawn subtree child");
    app.outliner.select_single(&mut app.host, Some(sub_parent));
    app.outliner.toggle_multi_select(&mut app.host, sub_child);
    let subtree_dups = app
        .outliner
        .duplicate_selected(&mut app.host)
        .expect("duplicate subtree");
    assert_eq!(subtree_dups.len(), 2);
    let dup_parent = subtree_dups[0];
    let dup_child = subtree_dups[1];
    {
        let scene = &app.host.unified().scene;
        assert_eq!(scene.get(dup_parent).unwrap().parent, Some(root));
        assert_eq!(scene.get(dup_child).unwrap().parent, Some(dup_parent));
        assert!(scene.get(dup_parent).unwrap().children.contains(&dup_child));
        assert!(
            !scene.get(sub_parent).unwrap().children.contains(&dup_child),
            "duplicated child must not remain parented to original parent"
        );
    }
    // Also verify reverse selection order [sub_child, sub_parent] preserves links
    app.outliner.select_single(&mut app.host, Some(sub_child));
    app.outliner.toggle_multi_select(&mut app.host, sub_parent);
    let rev_dups = app
        .outliner
        .duplicate_selected(&mut app.host)
        .expect("duplicate subtree reverse order");
    assert_eq!(rev_dups.len(), 2);
    let rev_child = rev_dups[0];
    let rev_parent = rev_dups[1];
    {
        let scene = &app.host.unified().scene;
        assert_eq!(scene.get(rev_child).unwrap().parent, Some(rev_parent));
        assert!(scene.get(rev_parent).unwrap().children.contains(&rev_child));
    }
    // Deleting original sub_parent must NOT affect dup_child's parent (still dup_parent)
    app.outliner.select_single(&mut app.host, Some(sub_parent));
    assert_eq!(app.outliner.delete_selected(&mut app.host).unwrap(), 1);
    assert_eq!(
        app.host.unified().scene.get(dup_child).unwrap().parent,
        Some(dup_parent)
    );

    // Exhausting undo/redo stack returns Ok(false)
    while app.undo().expect("drain undo") {}
    assert!(!app.undo().expect("undo after drain must return false"));
    while app.redo().expect("drain redo") {}
    assert!(!app.redo().expect("redo after drain must return false"));

    app.outliner.select_single(&mut app.host, Some(kept_eid));
    let dups = app
        .outliner
        .duplicate_selected(&mut app.host)
        .expect("duplicate");
    assert_eq!(dups.len(), 1);
    let del_count = app.outliner.delete_selected(&mut app.host).expect("delete dup");
    assert_eq!(del_count, 1);
    // Root entity cannot be deleted
    app.outliner.select_single(&mut app.host, Some(root));
    assert_eq!(app.outliner.delete_selected(&mut app.host).unwrap(), 0);

    // 7. Save & reopen .aether file round-trip
    let aether_path = dir.join("roundtrip_scene.aether");
    app.save_aether_path(&aether_path).expect("save .aether");
    let expected_hash = app.host.unified().deterministic_scene_hash();
    let expected_count = app.host.unified().scene.len();

    // Mutate scene, then reopen saved .aether
    let _: EntityId = app
        .outliner
        .spawn_primitive(&mut app.host, PrimitiveKind::Plane, Some(root))
        .expect("mutate after save");
    app.open_aether_path(&aether_path).expect("reopen .aether");
    assert_eq!(app.host.unified().scene.len(), expected_count);
    assert_eq!(app.host.unified().deterministic_scene_hash(), expected_hash);

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}
