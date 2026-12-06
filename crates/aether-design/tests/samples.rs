use aether_design::brief::{
    brief_from_str, brief_from_value, BriefError, Connection, LevelBrief, LinkKind, Space,
    SpaceKind,
};
use aether_design::scene::HandEdit;
use aether_design::{dispatch, generate, load_scene_json, report_for, revise, Keep};

fn arena() -> (serde_json::Value, LevelBrief) {
    let value: serde_json::Value =
        serde_json::from_str(include_str!("../briefs/arena.json")).unwrap();
    let brief = brief_from_value(&value).unwrap();
    (value, brief)
}

fn codes(brief: &LevelBrief) -> Vec<&'static str> {
    let scene = generate(brief, &Keep::default());
    report_for(brief, &scene)
        .diag
        .diagnostics
        .iter()
        .map(|d| d.code)
        .collect()
}

#[test]
fn samples_load_in_the_scene_graph_and_validate() {
    for text in [
        include_str!("../briefs/arena.json"),
        include_str!("../briefs/corridor_hub.json"),
        include_str!("../briefs/tower.json"),
    ] {
        let brief = brief_from_str(text).unwrap();
        let scene = generate(&brief, &Keep::default());
        let again = generate(&brief, &Keep::default());
        let json = serde_json::to_string(&scene).unwrap();
        assert_eq!(
            json,
            serde_json::to_string(&again).unwrap(),
            "deterministic"
        );
        let loaded = load_scene_json(&json).expect("scene loader");
        assert!(!loaded.graph.is_empty());
        assert!(loaded.brushes > 0);
        assert!(loaded.triangles > 0);
        let report = report_for(&brief, &scene);
        assert!(report.ok, "{}", report.markdown);
        assert!(report.svg.contains("<svg"));
        assert!(!report.pacing.is_empty());
        let floor = loaded
            .graph
            .nodes_iter()
            .find(|n| n.name.contains("_floor"))
            .unwrap();
        let again_loaded = load_scene_json(&json).unwrap();
        let floor2 = again_loaded
            .graph
            .nodes_iter()
            .find(|n| n.name == floor.name)
            .unwrap();
        assert_eq!(floor.id, floor2.id);
    }
}

#[test]
fn tower_stairs_respect_step_height() {
    let brief = brief_from_str(include_str!("../briefs/tower.json")).unwrap();
    let scene = generate(&brief, &Keep::default());
    let stairs: Vec<_> = scene
        .brushes
        .iter()
        .filter(|b| b.id.contains("_stairs_"))
        .collect();
    assert_eq!(stairs.len(), 2);
    for brush in stairs {
        let value = serde_json::to_value(brush).unwrap();
        assert_eq!(value["shape"]["kind"], "stairs");
        let steps = value["shape"]["steps"].as_u64().unwrap() as f32;
        let height = value["shape"]["height"].as_f64().unwrap() as f32;
        assert!(height / steps <= brief.metrics.step_height + 1.0e-3);
    }
}

#[test]
fn revise_keeps_ids_hand_and_layout() {
    let (value, brief) = arena();
    let mut scene = generate(&brief, &Keep::default());
    let ids: Vec<_> = scene.brushes.iter().map(|b| b.id.clone()).collect();
    scene.hand.insert(
        "gb_yard_floor".into(),
        HandEdit {
            material: Some("gold_emit".into()),
            ..HandEdit::default()
        },
    );
    let patch = serde_json::json!([{
        "op": "replace",
        "path": "/player_fantasy",
        "value": "a ghost who owns the yard"
    }]);
    let (next, revised) = revise(&value, &patch, Some(&scene)).unwrap();
    assert_eq!(next.player_fantasy, "a ghost who owns the yard");
    let revised_ids: Vec<_> = revised.brushes.iter().map(|b| b.id.clone()).collect();
    assert_eq!(revised_ids, ids);
    let floor = revised
        .brushes
        .iter()
        .find(|b| b.id == "gb_yard_floor")
        .unwrap();
    assert_eq!(floor.material, "gold_emit");

    let grow = serde_json::json!([
        {"op":"add","path":"/spaces/-","value":{"id":"alcove","kind":"choke","size":[4,3,4]}},
        {"op":"add","path":"/connections/-","value":{"from":"yard","to":"alcove","kind":"door"}},
        {"op":"add","path":"/paths/optional/-","value":["alcove"]}
    ]);
    let (_, grown) = revise(&value, &grow, Some(&scene)).unwrap();
    for room in &scene.layout {
        let same = grown.layout.iter().find(|r| r.id == room.id).unwrap();
        assert_eq!(same.position, room.position);
    }
    assert!(grown.layout.iter().any(|r| r.id == "alcove"));
    assert!(grown.brushes.iter().any(|b| b.id == "gb_yard_floor"));
}

#[test]
fn broken_briefs_emit_level_codes() {
    let (value, base) = arena();
    let mut bad = value.clone();
    bad["schema"] = serde_json::json!("nope");
    match brief_from_value(&bad) {
        Err(BriefError::Invalid(diags)) => assert!(diags.iter().any(|d| d.code == "AE-LVL-0001")),
        other => panic!("expected lint, got {other:?}"),
    }

    let mut brief = base.clone();
    brief.spaces[0].size[1] = 1.2;
    assert!(codes(&brief).contains(&"AE-LVL-0007"));

    let mut brief = base.clone();
    brief.spaces[0].kind = SpaceKind::Corridor;
    brief.spaces[0].size = [0.5, 3.0, 8.0];
    assert!(codes(&brief).contains(&"AE-LVL-0006"));

    let mut brief = base.clone();
    brief.spaces.push(Space {
        id: "nook".into(),
        kind: SpaceKind::Choke,
        size: [4.0, 3.0, 4.0],
        floor: None,
        crouch: false,
    });
    brief.connections.push(Connection {
        from: "yard".into(),
        to: "nook".into(),
        kind: LinkKind::Door,
        width: Some(0.2),
        height: Some(2.0),
    });
    assert!(codes(&brief).contains(&"AE-LVL-0005"));

    let mut brief = base.clone();
    brief.spaces.push(Space {
        id: "pit".into(),
        kind: SpaceKind::Arena,
        size: [8.0, 4.0, 8.0],
        floor: None,
        crouch: false,
    });
    brief.objectives[0].space = "pit".into();
    brief.paths.critical = vec!["yard".into(), "pit".into()];
    let found = codes(&brief);
    assert!(found.contains(&"AE-LVL-0002"), "{found:?}");
    assert!(found.contains(&"AE-LVL-0003"), "{found:?}");

    let mut brief = base.clone();
    brief.time_to_traverse.critical_s = 0.05;
    assert!(codes(&brief).contains(&"AE-LVL-0004"));

    let mut brief = base.clone();
    brief.block_spawn_los = false;
    brief.cover_density = 0.0;
    assert!(codes(&brief).contains(&"AE-LVL-0010"));

    let mut brief = base.clone();
    brief.sightlines.max_m = 1.5;
    brief.cover_density = 0.0;
    assert!(codes(&brief).contains(&"AE-LVL-0009"));

    let mut brief = base.clone();
    brief.block_spawn_los = false;
    brief.cover_density = 0.5;
    brief.cover_spacing.min = 5.0;
    brief.spaces[0].size = [16.0, 4.0, 16.0];
    brief.spawns[0].at = Some([0.05, 0.05]);
    brief.spawns[1].at = Some([0.08, 0.08]);
    brief.objectives[0].at = Some([0.05, 0.12]);
    brief.landmarks[0].at = Some([0.1, 0.05]);
    let found = codes(&brief);
    assert!(found.contains(&"AE-LVL-0008"), "{found:?}");

    let mut brief = base.clone();
    brief.beats[0].intensity = 0.1;
    brief.beats[1].intensity = 0.95;
    assert!(codes(&brief).contains(&"AE-LVL-0011"));
}

#[test]
fn cli_exit_codes() {
    let dir = std::env::temp_dir().join(format!("aether-design-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let brief = dir.join("arena.json");
    let scene = dir.join("scene.json");
    std::fs::write(&brief, include_str!("../briefs/arena.json")).unwrap();
    let (code, json) = dispatch(&[
        "greybox".into(),
        "--brief".into(),
        brief.display().to_string(),
        "--out".into(),
        scene.display().to_string(),
        "--json".into(),
    ]);
    assert_eq!(code, 0, "{json}");
    assert!(scene.is_file());
    assert!(json.contains("\"svg\""));
    let (code, _) = dispatch(&[
        "validate".into(),
        "--brief".into(),
        brief.display().to_string(),
        "--scene".into(),
        scene.display().to_string(),
    ]);
    assert_eq!(code, 0);
    let bad = dir.join("bad.json");
    std::fs::write(&bad, "{").unwrap();
    let (code, _) = dispatch(&["report".into(), "--brief".into(), bad.display().to_string()]);
    assert_eq!(code, 2);
}
