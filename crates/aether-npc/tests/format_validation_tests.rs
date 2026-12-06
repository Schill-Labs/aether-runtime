//! Tests for JSON serialization/deserialization, `aether-diag` (`AE-NPC-*`) validation errors,
//! and verification of sample assets under `docs/npc/samples/`.

use aether_npc::{
    compile_behavior_tree_json_with_registry, load_utility_set_json, parse_behavior_tree_json,
    parse_npc_profile_json, parse_perception_json, parse_utility_set_json, validate_behavior_tree,
    validate_behavior_tree_with_registry, validate_perception_config, validate_utility_set,
    ActionRegistry, BehaviorTreeAsset, BlackboardCondition, BlackboardKeyDecl, BlackboardType,
    BlackboardValue, BtNodeDef, ConsiderationDef, NodeStatus, ParallelPolicy, PerceptionConfig,
    ResponseCurve, SelectionPolicy, UtilityActionDef, UtilitySet, BT_SCHEMA,
};
use serde_json::json;
use std::path::PathBuf;

fn sample_path(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/npc/samples")
        .join(file)
}

#[test]
fn sample_json_assets_parse_and_validate_cleanly() {
    let bt_src = std::fs::read_to_string(sample_path("guard_behavior_tree.json")).unwrap();
    let bt_asset = parse_behavior_tree_json(&bt_src).expect("valid guard BT sample");
    let bt_report = validate_behavior_tree(&bt_asset);
    assert!(bt_report.ok, "BT sample diagnostics: {bt_report}");

    let mut reg = ActionRegistry::<()>::new();
    for action in [
        "select_chase_tactic",
        "chase_target",
        "callout",
        "investigate_lkp",
        "scan_area",
        "patrol_waypoint",
    ] {
        reg.register_action_fn(action, |_, _| NodeStatus::Success);
    }
    let tree = compile_behavior_tree_json_with_registry(&bt_src, &reg).expect("compile sample BT");
    assert!(tree.node_count() >= 10);

    let util_src = std::fs::read_to_string(sample_path("guard_utility_set.json")).unwrap();
    let util_set = load_utility_set_json(&util_src).expect("valid guard utility sample");
    assert_eq!(util_set.actions.len(), 3);

    let profile_src = std::fs::read_to_string(sample_path("npc_profile.json")).unwrap();
    let profile = parse_npc_profile_json(&profile_src).expect("valid NPC profile sample");
    assert_eq!(profile.name, "courtyard_guard");
}

#[test]
fn malformed_json_and_wrong_schema_emit_coded_diagnostics() {
    let parse_err = parse_behavior_tree_json("{not valid json").unwrap_err();
    assert!(!parse_err.ok);
    assert_eq!(parse_err.diagnostics[0].code, "AE-NPC-0001");

    let bad_schema = r#"{
      "schema": "aether.npc.bt.v99",
      "name": "bad",
      "root": { "type": "wait", "duration_secs": 1.0 }
    }"#;
    let schema_err = parse_behavior_tree_json(bad_schema).unwrap_err();
    assert_eq!(schema_err.diagnostics[0].code, "AE-NPC-0002");
    assert_eq!(schema_err.diagnostics[0].span.as_deref(), Some("schema"));

    let bad_util_schema = r#"{
      "schema": "wrong",
      "name": "u",
      "actions": [{ "id": "a" }]
    }"#;
    let u_err = parse_utility_set_json(bad_util_schema).unwrap_err();
    assert_eq!(u_err.diagnostics[0].code, "AE-NPC-0002");

    let bad_perc_schema = r#"{
      "schema": "wrong",
      "name": "p",
      "config": {}
    }"#;
    let p_err = parse_perception_json(bad_perc_schema).unwrap_err();
    assert_eq!(p_err.diagnostics[0].code, "AE-NPC-0002");
}

#[test]
fn behavior_tree_validation_catches_all_structural_and_registry_errors() {
    let asset = BehaviorTreeAsset {
        schema: BT_SCHEMA.into(),
        name: "broken_tree".into(),
        blackboard: vec![
            BlackboardKeyDecl {
                key: "flag".into(),
                value_type: BlackboardType::Bool,
                default: Some(BlackboardValue::Int(1)), // AE-NPC-0107
            },
            BlackboardKeyDecl {
                key: "label".into(),
                value_type: BlackboardType::String,
                default: None,
            },
        ],
        root: BtNodeDef::Sequence {
            name: Some("Dup".into()),
            children: vec![
                BtNodeDef::Selector {
                    name: Some("Dup".into()), // AE-NPC-0108 warning
                    children: vec![],         // AE-NPC-0101
                },
                BtNodeDef::Parallel {
                    name: None,
                    policy: ParallelPolicy::Threshold {
                        success_threshold: 3, // AE-NPC-0102 (> 1 child)
                        failure_threshold: 1,
                    },
                    children: vec![BtNodeDef::Wait {
                        name: None,
                        duration_secs: -1.0, // AE-NPC-0103
                    }],
                },
                BtNodeDef::Repeater {
                    name: None,
                    count: Some(0), // AE-NPC-0104
                    stop_on_failure: true,
                    child: Box::new(BtNodeDef::Action {
                        name: None,
                        action: "   ".into(), // AE-NPC-0105
                        params: json!(null),
                    }),
                },
                BtNodeDef::BlackboardGuard {
                    name: None,
                    condition: BlackboardCondition::Gt {
                        key: "label".into(), // AE-NPC-0107 (numeric compare on String key)
                        value: 5.0,
                    },
                    abort: aether_npc::AbortMode::None,
                    child: Box::new(BtNodeDef::Action {
                        name: None,
                        action: "missing_action".into(), // AE-NPC-0106
                        params: json!(null),
                    }),
                },
            ],
        },
    };

    let reg = ActionRegistry::<()>::new();
    let report = validate_behavior_tree_with_registry(&asset, &reg);
    assert!(!report.ok);

    let codes: Vec<&str> = report.diagnostics.iter().map(|d| d.code).collect();
    for expected in [
        "AE-NPC-0101",
        "AE-NPC-0102",
        "AE-NPC-0103",
        "AE-NPC-0104",
        "AE-NPC-0105",
        "AE-NPC-0106",
        "AE-NPC-0107",
        "AE-NPC-0108",
    ] {
        assert!(
            codes.contains(&expected),
            "expected {expected} in {codes:?}"
        );
    }
}

#[test]
fn utility_and_perception_validation_emit_coded_diagnostics() {
    let empty_set = UtilitySet {
        name: "empty".into(),
        policy: SelectionPolicy::HighestScore,
        use_compensation: true,
        commitment_override_margin: None,
        actions: vec![],
    };
    let r_empty = validate_utility_set(&empty_set);
    assert_eq!(r_empty.diagnostics[0].code, "AE-NPC-0205");

    let broken_set = UtilitySet {
        name: "broken".into(),
        policy: SelectionPolicy::WeightedRandom {
            top_k: Some(0),    // AE-NPC-0202
            temperature: -0.5, // AE-NPC-0202
            min_score: 0.0,
        },
        use_compensation: true,
        commitment_override_margin: Some(-1.0), // AE-NPC-0202
        actions: vec![
            UtilityActionDef {
                id: "dup".into(),
                weight: -1.0, // AE-NPC-0202
                inertia_bonus: 0.0,
                min_commitment_secs: 0.0,
                cooldown_secs: 0.0,
                considerations: vec![ConsiderationDef {
                    name: None,
                    input_key: "hp".into(),
                    min: 100.0,
                    max: 50.0, // AE-NPC-0203
                    default_input: 0.0,
                    curve: ResponseCurve::PiecewiseLinear {
                        points: vec![[0.5, 0.2], [0.5, 0.9]], // AE-NPC-0204 non-increasing x
                    },
                    invert: false,
                }],
            },
            UtilityActionDef {
                id: "dup".into(), // AE-NPC-0201
                weight: 1.0,
                inertia_bonus: 0.0,
                min_commitment_secs: 0.0,
                cooldown_secs: 0.0,
                considerations: vec![],
            },
        ],
    };
    let r_broken = validate_utility_set(&broken_set);
    let u_codes: Vec<&str> = r_broken.diagnostics.iter().map(|d| d.code).collect();
    for expected in ["AE-NPC-0201", "AE-NPC-0202", "AE-NPC-0203", "AE-NPC-0204"] {
        assert!(
            u_codes.contains(&expected),
            "expected {expected} in {u_codes:?}"
        );
    }

    let mut bad_perc = PerceptionConfig::default();
    bad_perc.sight.fov_deg = 120.0;
    bad_perc.sight.peripheral_fov_deg = 90.0; // invalid < fov_deg
    bad_perc.awareness.suspicious_threshold = 0.9;
    bad_perc.awareness.alerted_threshold = 0.5; // invalid < suspicious
    let r_perc = validate_perception_config(&bad_perc);
    assert!(!r_perc.ok);
    assert!(r_perc.diagnostics.iter().all(|d| d.code == "AE-NPC-0301"));
}
