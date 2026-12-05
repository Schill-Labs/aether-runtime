//! Behaviour of the editor command core. Each test states what it would catch.

use aether_core::world_doc::{EntityId, UnifiedScene};
use aether_editor::fields::{self, FieldKind, FieldSpec};
use aether_editor::{registry, CommandKind, EditorSession, Space, TransformOp};
use glam::Vec3;
use serde_json::{json, Value};
use std::collections::BTreeSet;

fn new_scene() -> (UnifiedScene, EditorSession) {
    let mut scene = UnifiedScene::new("test");
    let root = scene.spawn("World");
    scene.get_mut(root).unwrap().tags.insert("root".into());
    scene.propagate_transforms();
    (scene, EditorSession::new())
}

fn run(s: &mut EditorSession, scene: &mut UnifiedScene, name: &str, args: Value) -> Value {
    s.execute(scene, name, &args)
        .unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

fn spawn(s: &mut EditorSession, scene: &mut UnifiedScene, kind: &str, at: [f32; 3]) -> u64 {
    run(s, scene, "spawn", json!({"kind": kind, "position": at}))["id"]
        .as_u64()
        .unwrap()
}

/// Everything a document holds, without derived matrices.
fn state(scene: &UnifiedScene) -> Value {
    let mut entities = serde_json::to_value(scene.entities.values().collect::<Vec<_>>()).unwrap();
    for e in entities.as_array_mut().unwrap() {
        e.as_object_mut().unwrap().remove("world_matrix");
    }
    json!({
        "entities": entities,
        "materials": scene.materials.values().collect::<Vec<_>>(),
        "prefabs": scene.prefabs.values().collect::<Vec<_>>(),
        "weather": scene.weather,
        "camera": scene.active_camera,
        "name": scene.name,
    })
}

fn close(a: &Value, b: &Value, at: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            if (x - y).abs() > 1e-4 * x.abs().max(1.0) {
                out.push(format!("{at}: {x} != {y}"));
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (x, y)) in x.iter().zip(y).enumerate() {
                close(x, y, &format!("{at}[{i}]"), out);
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for k in keys {
                close(
                    x.get(k).unwrap_or(&Value::Null),
                    y.get(k).unwrap_or(&Value::Null),
                    &format!("{at}.{k}"),
                    out,
                );
            }
        }
        _ => {
            if a != b {
                out.push(format!("{at}: {a} != {b}"));
            }
        }
    }
}

fn assert_close(a: &Value, b: &Value, what: &str) {
    let mut diff = Vec::new();
    close(a, b, "", &mut diff);
    assert!(diff.is_empty(), "{what}:\n{}", diff.join("\n"));
}

/// A valid value for `spec` that differs from `current`.
fn other_value(spec: &FieldSpec, current: &Value) -> Value {
    let special = match spec.path {
        "light.inner_cone_deg" => Some(json!(11.0)),
        "light.outer_cone_deg" => Some(json!(61.0)),
        "camera.znear" => Some(json!(0.25)),
        "camera.zfar" => Some(json!(512.0)),
        "audio.min_dist" => Some(json!(2.0)),
        "audio.max_dist" => Some(json!(64.0)),
        "mesh.bounds_min" => Some(json!([-1.0, -2.0, -3.0])),
        "mesh.bounds_max" => Some(json!([1.0, 2.0, 3.0])),
        "transform.rotation_deg" => Some(json!([10.0, 20.0, 30.0])),
        "script.vars" => Some(json!({"speed": 2.5, "jump height": 1.25})),
        "textures" => Some(json!({"base_color": "content:a/b.png#tex:srgb", "normal": "n"})),
        "texture_asset_ids" => Some(json!({"base_color": "abc"})),
        "tags" => Some(json!(["env:content:sky/a.hdr", "two words", "plain"])),
        _ => None,
    };
    if let Some(v) = special {
        return v;
    }
    let numbers = [0.25, 0.75, 1.5, 3.0, 24.0, 1500.0];
    match spec.kind {
        FieldKind::Float { .. } => numbers
            .iter()
            .map(|&n| json!(n))
            .find(|v| fields::validate(spec, v).is_ok() && v != current)
            .expect("number"),
        FieldKind::Int { .. } => [3, 5, 7]
            .iter()
            .map(|&n| json!(n))
            .find(|v| fields::validate(spec, v).is_ok() && v != current)
            .expect("integer"),
        FieldKind::Bool => json!(!current.as_bool().unwrap_or(false)),
        FieldKind::Text | FieldKind::OptionalText => json!(format!("v {} \"q\"", spec.path)),
        FieldKind::Enum(o) => json!(o.iter().find(|o| current.as_str() != Some(o)).unwrap()),
        FieldKind::Vector { len, min, .. } | FieldKind::OptionalVector { len, min, .. } => {
            let base: &[f64] = if min > 0.0 {
                &[0.5, 1.5, 2.5, 3.5]
            } else {
                &[0.25, -0.5, 0.75, 1.0]
            };
            let v = json!(&base[..len]);
            if fields::validate(spec, &v).is_ok() {
                v
            } else {
                json!(&[0.25, 0.5, 0.75, 1.0][..len])
            }
        }
        FieldKind::StringList => json!(["a"]),
        FieldKind::Json | FieldKind::ReadOnly => current.clone(),
    }
}

/// A document in which every editable field of every component differs from its default.
fn fully_populated() -> (UnifiedScene, EditorSession, EntityId) {
    let (mut scene, mut s) = new_scene();
    let id = spawn(&mut s, &mut scene, "cube", [1.0, 2.0, 3.0]);
    for c in fields::COMPONENTS {
        if *c != "mesh" {
            run(
                &mut s,
                &mut scene,
                "add_component",
                json!({"ids": [id], "component": c}),
            );
        }
    }
    let eid = EntityId(id);
    for spec in fields::ENTITY_FIELDS {
        if spec.kind == FieldKind::ReadOnly {
            continue;
        }
        let current = fields::get(&scene, eid, spec.path).unwrap();
        let value = other_value(spec, &current);
        run(
            &mut s,
            &mut scene,
            "set",
            json!({"ids": [id], "field": spec.path, "value": value}),
        );
    }
    let material = scene.get(eid).unwrap().material.unwrap();
    for spec in fields::MATERIAL_FIELDS {
        if spec.kind == FieldKind::ReadOnly || spec.path.starts_with("graph_") {
            continue;
        }
        let current = fields::get_material(&scene, material, spec.path).unwrap();
        let value = other_value(spec, &current);
        run(
            &mut s,
            &mut scene,
            "material_set",
            json!({"material": material.0, "field": spec.path, "value": value}),
        );
    }
    for spec in fields::WEATHER_FIELDS {
        let current = serde_json::to_value(&scene.weather).unwrap()[spec.path].clone();
        let value = other_value(spec, &current);
        run(
            &mut s,
            &mut scene,
            "weather_set",
            json!({"field": spec.path, "value": value}),
        );
    }
    let child = spawn(&mut s, &mut scene, "sphere", [0.0, 1.0, 0.0]);
    run(
        &mut s,
        &mut scene,
        "set_parent",
        json!({"ids": [child], "parent": id}),
    );
    run(
        &mut s,
        &mut scene,
        "prefab_create",
        json!({"ids": [id], "name": "rig one"}),
    );
    run(
        &mut s,
        &mut scene,
        "camera_from_view",
        json!({"name": "shot"}),
    );
    {
        let e = scene.get_mut(eid).unwrap();
        let pose = e.skeleton_pose.as_mut().unwrap();
        pose.bone_matrices = vec![glam::Mat4::from_translation(Vec3::ONE).to_cols_array_2d()];
        pose.morph_weights[3] = 0.5;
    }
    scene.propagate_transforms();
    (scene, s, eid)
}

/// Catches: a component field the details panel cannot show or edit.
#[test]
fn every_serialised_component_key_has_a_field_spec() {
    let (scene, _, id) = fully_populated();
    let entity = serde_json::to_value(scene.get(id).unwrap()).unwrap();
    let mut missing = Vec::new();
    for component in fields::COMPONENTS.iter().chain(&["prefab_instance"]) {
        let obj = entity[*component]
            .as_object()
            .unwrap_or_else(|| panic!("{component} missing from the populated entity"));
        for key in obj.keys() {
            let path = format!("{component}.{key}");
            if !fields::ENTITY_FIELDS.iter().any(|f| f.path == path) {
                missing.push(path);
            }
        }
    }
    let material = &scene.materials[&scene.get(id).unwrap().material.unwrap()];
    for key in serde_json::to_value(material)
        .unwrap()
        .as_object()
        .unwrap()
        .keys()
    {
        if !fields::MATERIAL_FIELDS.iter().any(|f| f.path == key) {
            missing.push(format!("material.{key}"));
        }
    }
    for key in serde_json::to_value(&scene.weather)
        .unwrap()
        .as_object()
        .unwrap()
        .keys()
    {
        if !fields::WEATHER_FIELDS.iter().any(|f| f.path == key) {
            missing.push(format!("weather.{key}"));
        }
    }
    assert!(missing.is_empty(), "fields without a spec: {missing:?}");
}

/// Catches: any value the `.aether` format drops or alters on save and reopen.
#[test]
fn save_and_reload_keeps_every_field() {
    let (scene, _, _) = fully_populated();
    let text = scene.to_aether_text();
    let loaded = UnifiedScene::from_aether_text(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert_close(
        &state(&scene),
        &state(&loaded),
        "reload changed the document",
    );
    assert_eq!(
        text,
        loaded.to_aether_text(),
        "second save differs from the first"
    );
}

/// Catches: an edit command without a working undo or redo, and a new command added without
/// coverage here.
#[test]
fn every_edit_command_undoes_and_redoes_exactly() {
    let (mut scene, mut s) = new_scene();
    let mut covered: BTreeSet<String> = BTreeSet::new();
    let a = spawn(&mut s, &mut scene, "cube", [0.0, 0.5, 0.0]);
    let b = spawn(&mut s, &mut scene, "sphere", [2.0, 0.5, 0.3]);
    let mut step = |s: &mut EditorSession, scene: &mut UnifiedScene, name: &str, args: Value| {
        let before = state(scene);
        let selection = s.selection.clone();
        let depth = s.history.undo_len();
        let out = run(s, scene, name, args);
        let after = state(scene);
        assert_ne!(before, after, "{name} changed nothing");
        assert_eq!(
            s.history.undo_len(),
            depth + 1,
            "{name} is not exactly one undo entry"
        );
        assert!(s.undo(scene), "{name}: nothing to undo");
        assert_close(&before, &state(scene), &format!("undo of {name}"));
        assert_eq!(s.selection, selection, "undo of {name} lost the selection");
        assert!(s.redo(scene), "{name}: nothing to redo");
        assert_close(&after, &state(scene), &format!("redo of {name}"));
        covered.insert(name.to_string());
        out
    };
    let c = step(&mut s, &mut scene, "spawn", json!({"kind": "point_light"}))["id"]
        .as_u64()
        .unwrap();
    step(
        &mut s,
        &mut scene,
        "rename",
        json!({"id": a, "name": "Anchor"}),
    );
    step(
        &mut s,
        &mut scene,
        "set_visible",
        json!({"ids": [b], "visible": false}),
    );
    step(
        &mut s,
        &mut scene,
        "set",
        json!({"ids": [c], "field": "light.intensity", "value": 42.0}),
    );
    step(
        &mut s,
        &mut scene,
        "add_component",
        json!({"ids": [a], "component": "physics"}),
    );
    step(
        &mut s,
        &mut scene,
        "remove_component",
        json!({"ids": [a], "component": "physics"}),
    );
    step(
        &mut s,
        &mut scene,
        "add_component",
        json!({"ids": [a], "component": "jiggle"}),
    );
    step(
        &mut s,
        &mut scene,
        "jiggle_add_chain",
        json!({"ids": [a], "bones": [3, 4, 5], "preset": "cape", "name": "cloak"}),
    );
    step(
        &mut s,
        &mut scene,
        "set",
        json!({"ids": [a], "field": "jiggle.chain.0.stiffness", "value": 0.4}),
    );
    step(
        &mut s,
        &mut scene,
        "jiggle_add_collider",
        json!({"ids": [a], "bone": 1, "kind": "capsule", "radius": 0.2}),
    );
    step(
        &mut s,
        &mut scene,
        "jiggle_remove_collider",
        json!({"ids": [a], "collider": 0}),
    );
    step(
        &mut s,
        &mut scene,
        "jiggle_remove_chain",
        json!({"ids": [a], "chain": 0}),
    );
    step(
        &mut s,
        &mut scene,
        "remove_component",
        json!({"ids": [a], "component": "jiggle"}),
    );
    step(
        &mut s,
        &mut scene,
        "translate",
        json!({"ids": [a, b], "delta": [1.0, 0.0, 2.0]}),
    );
    step(
        &mut s,
        &mut scene,
        "rotate",
        json!({"ids": [a, b], "axis": "y", "degrees": 45.0}),
    );
    step(
        &mut s,
        &mut scene,
        "scale",
        json!({"ids": [a], "factor": [2.0, 1.0, 1.0]}),
    );
    step(
        &mut s,
        &mut scene,
        "align_to_grid",
        json!({"ids": [b], "step": 1.0}),
    );
    step(
        &mut s,
        &mut scene,
        "arrange_grid",
        json!({"ids": [a, b, c], "columns": 2, "spacing": 3.0}),
    );
    let copies = step(
        &mut s,
        &mut scene,
        "duplicate",
        json!({"ids": [a], "count": 3}),
    );
    let first_copy = copies["ids"][0].as_u64().unwrap();
    step(&mut s, &mut scene, "delete", json!({"ids": [first_copy]}));
    let second = copies["ids"][1].as_u64().unwrap();
    step(&mut s, &mut scene, "cut", json!({"ids": [second]}));
    step(&mut s, &mut scene, "paste", json!({}));
    let group = step(&mut s, &mut scene, "group", json!({"ids": [a, b]}))["id"]
        .as_u64()
        .unwrap();
    step(
        &mut s,
        &mut scene,
        "set_parent",
        json!({"ids": [c], "parent": group}),
    );
    step(&mut s, &mut scene, "ungroup", json!({"ids": [group]}));
    step(
        &mut s,
        &mut scene,
        "scatter",
        json!({"ids": [a], "count": 20, "radius": 10.0, "seed": 7}),
    );
    let m = step(
        &mut s,
        &mut scene,
        "material_create",
        json!({"name": "Red", "base_color": [1.0, 0.0, 0.0, 1.0]}),
    )["material"]
        .as_u64()
        .unwrap();
    step(
        &mut s,
        &mut scene,
        "material_set",
        json!({"material": m, "field": "roughness", "value": 0.1}),
    );
    step(
        &mut s,
        &mut scene,
        "material_assign",
        json!({"ids": [a], "material": m}),
    );
    let spare = step(
        &mut s,
        &mut scene,
        "material_create",
        json!({"name": "Spare"}),
    )["material"]
        .as_u64()
        .unwrap();
    step(
        &mut s,
        &mut scene,
        "material_delete",
        json!({"material": spare}),
    );
    step(
        &mut s,
        &mut scene,
        "prefab_create",
        json!({"ids": [a], "name": "Block"}),
    );
    let inst = step(
        &mut s,
        &mut scene,
        "prefab_spawn",
        json!({"name": "Block", "position": [5.0, 0.0, 0.0]}),
    )["ids"][0]
        .as_u64()
        .unwrap();
    step(
        &mut s,
        &mut scene,
        "set",
        json!({"ids": [inst], "field": "material.metallic", "value": 0.9}),
    );
    step(&mut s, &mut scene, "prefab_revert", json!({"ids": [inst]}));
    step(
        &mut s,
        &mut scene,
        "set",
        json!({"ids": [inst], "field": "material.metallic", "value": 0.8}),
    );
    step(&mut s, &mut scene, "prefab_apply", json!({"id": inst}));
    step(
        &mut s,
        &mut scene,
        "weather_set",
        json!({"field": "time_of_day_hour", "value": 18.5}),
    );
    step(&mut s, &mut scene, "camera_from_view", json!({}));
    let cam2 = step(&mut s, &mut scene, "spawn", json!({"kind": "camera"}))["id"]
        .as_u64()
        .unwrap();
    step(&mut s, &mut scene, "camera_activate", json!({"id": cam2}));
    step(
        &mut s,
        &mut scene,
        "batch",
        json!({"commands": [
            {"name": "spawn", "args": {"kind": "cube"}},
            {"name": "translate", "args": {"delta": [0.0, 3.0, 0.0]}}
        ]}),
    );
    let missing: Vec<&str> = registry()
        .iter()
        .filter(|c| c.kind == CommandKind::Edit && !covered.contains(c.name))
        .map(|c| c.name)
        .collect();
    assert!(
        missing.is_empty(),
        "edit commands without undo coverage: {missing:?}"
    );

    let end = state(&scene);
    let depth = s.history.undo_len();
    run(&mut s, &mut scene, "undo", json!({"count": depth}));
    assert_eq!(
        scene.entities.len(),
        1,
        "undoing everything leaves only the root"
    );
    run(&mut s, &mut scene, "redo", json!({"count": depth}));
    assert_close(&end, &state(&scene), "redo of the whole history");
}

/// Catches: a half-applied failed command, and failed commands polluting the history.
#[test]
fn a_failed_command_changes_nothing() {
    let (mut scene, mut s) = new_scene();
    let a = spawn(&mut s, &mut scene, "cube", [0.0, 0.5, 0.0]);
    let before = state(&scene);
    let depth = s.history.undo_len();
    let bad = [
        (
            "set",
            json!({"ids": [a], "field": "material.roughness", "value": 3.0}),
        ),
        (
            "set",
            json!({"ids": [a], "field": "transform.scale", "value": [0.0, 1.0, 1.0]}),
        ),
        (
            "set",
            json!({"ids": [a], "field": "light.intensity", "value": 1.0}),
        ),
        ("translate", json!({"ids": [a], "delta": [1.0, 0.0]})),
        (
            "translate",
            json!({"ids": [a], "delta": [1.0, 0.0, 0.0], "speed": 2}),
        ),
        ("delete", json!({"ids": [999_999]})),
        ("delete", json!({"ids": [1]})),
        (
            "batch",
            json!({"commands": [
                {"name": "spawn", "args": {"kind": "cube"}},
                {"name": "delete", "args": {"ids": [999_999]}}
            ]}),
        ),
    ];
    for (name, args) in bad {
        assert!(
            s.execute(&mut scene, name, &args).is_err(),
            "{name} {args} was accepted"
        );
        assert_close(&before, &state(&scene), &format!("failed {name}"));
        assert_eq!(
            s.history.undo_len(),
            depth,
            "failed {name} left an undo entry"
        );
        assert_eq!(s.selection, vec![EntityId(a)]);
    }
}

fn world(scene: &UnifiedScene, id: u64) -> Vec3 {
    aether_editor::math::position(aether_editor::math::world_matrix(scene, EntityId(id)))
}

/// Catches: re-parenting that moves objects, group rotation ignoring the shared pivot, and
/// children being transformed twice when parent and child are both selected.
#[test]
fn hierarchy_transforms_keep_world_positions() {
    let (mut scene, mut s) = new_scene();
    let a = spawn(&mut s, &mut scene, "cube", [4.0, 0.5, 0.0]);
    let b = spawn(&mut s, &mut scene, "cube", [6.0, 0.5, 0.0]);
    let g = run(&mut s, &mut scene, "group", json!({"ids": [a, b]}))["id"]
        .as_u64()
        .unwrap();
    assert!(world(&scene, a).distance(Vec3::new(4.0, 0.5, 0.0)) < 1e-4);
    assert!(world(&scene, g).distance(Vec3::new(5.0, 0.5, 0.0)) < 1e-4);
    run(
        &mut s,
        &mut scene,
        "rotate",
        json!({"ids": [g], "axis": "y", "degrees": 90.0}),
    );
    assert!(
        world(&scene, a).distance(Vec3::new(5.0, 0.5, 1.0)) < 1e-3,
        "{}",
        world(&scene, a)
    );
    run(
        &mut s,
        &mut scene,
        "translate",
        json!({"ids": [g, a], "delta": [0.0, 1.0, 0.0]}),
    );
    assert!(
        (world(&scene, a).y - 1.5).abs() < 1e-4,
        "child moved twice: {}",
        world(&scene, a)
    );
    let before = world(&scene, b);
    run(
        &mut s,
        &mut scene,
        "set_parent",
        json!({"ids": [b], "parent": null}),
    );
    assert!(world(&scene, b).distance(before) < 1e-3);
    assert!(
        s.execute(&mut scene, "set_parent", &json!({"ids": [g], "parent": a}))
            .is_err(),
        "a cycle was accepted"
    );
}

/// Catches: gizmo drags that accumulate per mouse event, ignore snapping, cannot be cancelled or
/// leave more than one undo entry.
#[test]
fn a_drag_is_one_undo_entry_measured_from_its_start() {
    let (mut scene, mut s) = new_scene();
    let a = spawn(&mut s, &mut scene, "cube", [0.0, 0.5, 0.0]);
    run(
        &mut s,
        &mut scene,
        "snap_set",
        json!({"enabled": true, "translate_m": 0.5}),
    );
    let depth = s.history.undo_len();
    let start = state(&scene);
    s.begin_drag(&scene, &[EntityId(a)], "Move").unwrap();
    for i in 1..=40 {
        let d = Vec3::new(i as f32 * 0.06, 0.0, 0.0);
        s.update_drag(&mut scene, TransformOp::Translate(d), Space::World)
            .unwrap();
    }
    assert!(
        (world(&scene, a).x - 2.5).abs() < 1e-5,
        "{}",
        world(&scene, a)
    );
    assert!(s
        .execute(&mut scene, "delete", &json!({"ids": [a]}))
        .is_err());
    assert!(s.end_drag(&mut scene));
    assert_eq!(s.history.undo_len(), depth + 1);
    s.undo(&mut scene);
    assert_close(&start, &state(&scene), "undo of a drag");

    s.begin_drag(&scene, &[EntityId(a)], "Move").unwrap();
    s.update_drag(
        &mut scene,
        TransformOp::Translate(Vec3::X * 3.0),
        Space::World,
    )
    .unwrap();
    assert!(s.cancel_drag(&mut scene));
    assert_close(&start, &state(&scene), "cancelled drag");
}

/// Catches: edits made around the command system (legacy panels) being impossible to undo.
#[test]
fn external_edits_are_absorbed_into_the_history() {
    let (mut scene, mut s) = new_scene();
    let a = spawn(&mut s, &mut scene, "cube", [0.0, 0.5, 0.0]);
    s.track_external(&scene);
    let before = state(&scene);
    scene.get_mut(EntityId(a)).unwrap().name = "poked".into();
    assert!(s.has_unseen_changes(&scene));
    assert!(s.absorb_external(&scene, "panel"));
    assert!(s.undo(&mut scene));
    assert_close(&before, &state(&scene), "undo of an absorbed edit");
}

/// Catches: box or click selection that misses visible objects or selects ones outside.
#[test]
fn picking_and_box_selection_follow_the_view() {
    let (mut scene, mut s) = new_scene();
    let left = spawn(&mut s, &mut scene, "cube", [-3.0, 0.0, 0.0]);
    let mid = spawn(&mut s, &mut scene, "cube", [0.0, 0.0, 0.0]);
    let right = spawn(&mut s, &mut scene, "cube", [3.0, 0.0, 0.0]);
    run(
        &mut s,
        &mut scene,
        "view_set",
        json!({"eye": [0.0, 0.0, 12.0], "target": [0.0, 0.0, 0.0], "width": 800.0, "height": 600.0}),
    );
    run(&mut s, &mut scene, "pick", json!({"x": 400.0, "y": 300.0}));
    assert_eq!(s.selection, vec![EntityId(mid)]);
    run(
        &mut s,
        &mut scene,
        "select_box",
        json!({"x0": 0.0, "y0": 0.0, "x1": 420.0, "y1": 600.0}),
    );
    assert_eq!(s.selection, vec![EntityId(left), EntityId(mid)]);
    run(
        &mut s,
        &mut scene,
        "select_box",
        json!({"x0": 500.0, "y0": 0.0, "x1": 800.0, "y1": 600.0, "mode": "add"}),
    );
    assert!(s.selection.contains(&EntityId(right)));
    run(&mut s, &mut scene, "pick", json!({"x": 5.0, "y": 5.0}));
    assert!(s.selection.is_empty(), "clicking empty space deselects");
}

/// Catches: a prefab override lost when the prefab is applied from another instance, and an
/// override on one instance leaking into the others through a shared material.
#[test]
fn prefab_overrides_survive_apply_and_do_not_leak() {
    let (mut scene, mut s) = new_scene();
    let a = spawn(&mut s, &mut scene, "cube", [0.0, 0.5, 0.0]);
    run(
        &mut s,
        &mut scene,
        "prefab_create",
        json!({"ids": [a], "name": "Crate"}),
    );
    let inst = |s: &mut EditorSession, scene: &mut UnifiedScene| {
        run(s, scene, "prefab_spawn", json!({"name": "Crate"}))["ids"][0]
            .as_u64()
            .unwrap()
    };
    let b = inst(&mut s, &mut scene);
    let c = inst(&mut s, &mut scene);
    run(
        &mut s,
        &mut scene,
        "set",
        json!({"ids": [b], "field": "material.roughness", "value": 0.05}),
    );
    let rough = |scene: &UnifiedScene, id: u64| {
        scene.materials[&scene.get(EntityId(id)).unwrap().material.unwrap()].roughness
    };
    assert!((rough(&scene, b) - 0.05).abs() < 1e-6);
    assert!(
        (rough(&scene, a) - 0.5).abs() < 1e-6,
        "override leaked to the source"
    );
    assert!(
        (rough(&scene, c) - 0.5).abs() < 1e-6,
        "override leaked to another instance"
    );
    run(
        &mut s,
        &mut scene,
        "add_component",
        json!({"ids": [a], "component": "light"}),
    );
    run(&mut s, &mut scene, "prefab_apply", json!({"id": a}));
    assert!(
        scene.get(EntityId(c)).unwrap().light.is_some(),
        "apply did not update instances"
    );
    assert!(
        (rough(&scene, b) - 0.05).abs() < 1e-6,
        "apply overwrote an override"
    );
}

/// Catches: scatter that is not reproducible from its seed.
#[test]
fn scatter_is_deterministic_and_respects_spacing() {
    let place = |seed: u64| {
        let (mut scene, mut s) = new_scene();
        let a = spawn(&mut s, &mut scene, "spire", [0.0, 1.6, 0.0]);
        let out = run(
            &mut s,
            &mut scene,
            "scatter",
            json!({"ids": [a], "count": 60, "radius": 20.0, "seed": seed, "min_spacing": 1.5}),
        );
        let group = EntityId(out["group"].as_u64().unwrap());
        let ids = scene.get(group).unwrap().children.clone();
        assert_eq!(ids.len() as u64, out["placed"].as_u64().unwrap());
        let points: Vec<Vec3> = ids.iter().map(|i| world(&scene, i.0)).collect();
        for (i, p) in points.iter().enumerate() {
            assert!(p.x.hypot(p.z) <= 20.01);
            for q in &points[i + 1..] {
                assert!(
                    (p.x - q.x).hypot(p.z - q.z) >= 1.49,
                    "closer than min_spacing"
                );
            }
        }
        points
    };
    assert_eq!(place(3), place(3));
    assert_ne!(place(3), place(4));
}

// Catches: a huge number becoming infinity as f32, which saves as `null` and will not reopen.
#[test]
fn numbers_that_would_overflow_are_refused() {
    let (mut scene, mut s) = new_scene();
    let a = spawn(&mut s, &mut scene, "cube", [0.0, 0.5, 0.0]);
    let before = state(&scene);
    for (name, args) in [
        (
            "spawn",
            json!({"kind": "cube", "position": [1e39, 0.0, 0.0]}),
        ),
        ("translate", json!({"ids": [a], "delta": [0.0, 1e300, 0.0]})),
        (
            "duplicate",
            json!({"ids": [a], "offset": [1e38, 0.0, 0.0], "count": 100}),
        ),
        (
            "scatter",
            json!({"ids": [a], "count": 3, "radius": 5.0, "center": [1e39, 0.0, 0.0]}),
        ),
        (
            "batch",
            json!({"commands": [{"name": "spawn", "args": {"kind": "cube", "position": [0.0, 1e39, 0.0]}}]}),
        ),
    ] {
        assert!(
            s.execute(&mut scene, name, &args).is_err(),
            "{name} {args} was accepted"
        );
        assert_close(&before, &state(&scene), name);
    }
}

// Catches: one command or batch creating entities without bound and hanging the editor.
#[test]
fn creation_is_capped_per_step() {
    let (mut scene, mut s) = new_scene();
    let a = spawn(&mut s, &mut scene, "cube", [0.0, 0.5, 0.0]);
    let mut ids = vec![a];
    ids.extend(
        run(
            &mut s,
            &mut scene,
            "duplicate",
            json!({"ids": [a], "count": 9}),
        )["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap()),
    );
    run(&mut s, &mut scene, "group", json!({"ids": ids}));
    let group = s.selection[0].0;
    let count = scene.entities.len();
    // 11 nodes x 20000 copies is over the scatter cap.
    assert!(s
        .execute(
            &mut scene,
            "scatter",
            &json!({"ids": [group], "count": 20000, "radius": 50.0})
        )
        .is_err());
    // Each duplicate is allowed alone; together they pass the per-step cap.
    let one = json!({"name": "duplicate", "args": {"ids": [group], "count": 8000}});
    assert!(s
        .execute(&mut scene, "batch", &json!({"commands": [one, one, one]}))
        .is_err());
    assert_eq!(scene.entities.len(), count);
}

/// Catches: a failed batch leaving snapping, the view or the clipboard changed.
#[test]
fn a_failed_batch_restores_snap_view_and_clipboard() {
    let (mut scene, mut s) = new_scene();
    let id = spawn(&mut s, &mut scene, "cube", [0.0, 0.0, 0.0]);
    let (snap, view) = (s.snap, s.view);
    let batch = json!({"commands": [
        {"name": "snap_set", "args": {"enabled": true, "translate_m": 7.0}},
        {"name": "view_set", "args": {"eye": [9.0, 9.0, 9.0]}},
        {"name": "copy", "args": {"ids": [id]}},
        {"name": "delete", "args": {"ids": [999999]}},
    ]});
    assert!(s.execute(&mut scene, "batch", &batch).is_err());
    assert_eq!(s.snap, snap);
    assert_eq!(s.view, view);
    assert!(s.execute(&mut scene, "paste", &json!({})).is_err());
}

/// Catches: the material panel's apply losing the emitted light, or taking more than one undo.
#[test]
fn a_new_material_with_emissive_is_one_undo_step() {
    let (mut scene, mut s) = new_scene();
    let id = spawn(&mut s, &mut scene, "cube", [0.0, 0.0, 0.0]);
    let before = state(&scene);
    let args = json!({"name": "Glow", "emissive": [2.0, 1.0, 0.0], "assign": [id]});
    let made = run(&mut s, &mut scene, "material_create", args)["material"].clone();
    let material = scene.get(EntityId(id)).unwrap().material.unwrap();
    assert_eq!(json!(material.0), made);
    assert_eq!(scene.materials[&material].emissive, [2.0, 1.0, 0.0]);
    run(&mut s, &mut scene, "undo", json!({}));
    let mut differences = Vec::new();
    close(&before, &state(&scene), "scene", &mut differences);
    assert!(differences.is_empty(), "{differences:?}");
}
