//! Tests for Utility AI response curves, Dave Mark compensation factor, tie-breaking,
//! inertia/commitment hysteresis, seeded weighted random sampling, and debug breakdowns.

use aether_npc::{
    apply_compensation, Blackboard, BlackboardValue, ConsiderationDef, ResponseCurve,
    SelectionPolicy, SelectionReason, UtilityActionDef, UtilityBrain, UtilitySet,
};
use std::collections::BTreeMap;

#[test]
fn response_curves_evaluate_accurately() {
    let lin = ResponseCurve::Linear {
        slope: 2.0,
        intercept: -0.5,
    };
    assert!((lin.evaluate(0.0) - 0.0).abs() < 1e-6);
    assert!((lin.evaluate(0.5) - 0.5).abs() < 1e-6);
    assert!((lin.evaluate(0.75) - 1.0).abs() < 1e-6);

    let quad = ResponseCurve::quadratic(2.0);
    assert!((quad.evaluate(0.5) - 0.25).abs() < 1e-6);
    assert!((quad.evaluate(1.0) - 1.0).abs() < 1e-6);

    let logi = ResponseCurve::logistic(10.0, 0.5);
    assert!((logi.evaluate(0.5) - 0.5).abs() < 1e-6);
    assert!(logi.evaluate(0.8) > 0.9);
    assert!(logi.evaluate(0.2) < 0.1);

    let pw =
        ResponseCurve::piecewise_linear(vec![[0.0, 0.0], [0.25, 0.8], [0.75, 0.8], [1.0, 0.2]]);
    assert!((pw.evaluate(0.0) - 0.0).abs() < 1e-6);
    assert!((pw.evaluate(0.125) - 0.4).abs() < 1e-6);
    assert!((pw.evaluate(0.5) - 0.8).abs() < 1e-6);
    assert!((pw.evaluate(0.875) - 0.5).abs() < 1e-6);
    assert!((pw.evaluate(1.0) - 0.2).abs() < 1e-6);
}

#[test]
fn compensation_factor_prevents_multi_axis_penalty_and_preserves_veto() {
    // 3 considerations each at 0.8 -> raw = 0.512
    // mod = 1 - 1/3 = 2/3, makeup = (1 - 0.512) * 2/3 = 0.32533, comp = 0.512 + 0.32533*0.512 = 0.67857
    let (mod_f, comp) = apply_compensation(0.8f32.powi(3), 3);
    assert!((mod_f - (2.0 / 3.0)).abs() < 1e-5);
    assert!(comp > 0.67 && comp < 0.69);

    // Veto (0.0) always remains 0.0
    let (_, zero_comp) = apply_compensation(0.0, 4);
    assert_eq!(zero_comp, 0.0);

    // Compare 1-axis (0.65) vs 3-axis (0.8, 0.8, 0.8):
    // Without compensation 0.512 < 0.65; with compensation 0.6786 > 0.65!
    let mut bb = Blackboard::new();
    bb.set("a", BlackboardValue::Float(0.65)).unwrap();
    bb.set("b", BlackboardValue::Float(0.80)).unwrap();

    let make_set = |use_compensation: bool| UtilitySet {
        name: "comp_test".into(),
        policy: SelectionPolicy::HighestScore,
        use_compensation,
        commitment_override_margin: None,
        actions: vec![
            UtilityActionDef {
                id: "simple_1_axis".into(),
                weight: 1.0,
                inertia_bonus: 0.0,
                min_commitment_secs: 0.0,
                cooldown_secs: 0.0,
                considerations: vec![ConsiderationDef {
                    name: None,
                    input_key: "a".into(),
                    min: 0.0,
                    max: 1.0,
                    default_input: 0.0,
                    curve: ResponseCurve::linear(),
                    invert: false,
                }],
            },
            UtilityActionDef {
                id: "rich_3_axis".into(),
                weight: 1.0,
                inertia_bonus: 0.0,
                min_commitment_secs: 0.0,
                cooldown_secs: 0.0,
                considerations: (0..3)
                    .map(|i| ConsiderationDef {
                        name: Some(format!("axis_{i}")),
                        input_key: "b".into(),
                        min: 0.0,
                        max: 1.0,
                        default_input: 0.0,
                        curve: ResponseCurve::linear(),
                        invert: false,
                    })
                    .collect(),
            },
        ],
    };

    let mut raw_brain = UtilityBrain::new(make_set(false), 1);
    let d_raw = raw_brain.select(&bb, 0.1);
    assert_eq!(d_raw.selected_action.as_deref(), Some("simple_1_axis"));

    let mut comp_brain = UtilityBrain::new(make_set(true), 1);
    let d_comp = comp_brain.select(&bb, 0.1);
    assert_eq!(d_comp.selected_action.as_deref(), Some("rich_3_axis"));
    assert!(d_comp.dump_text().contains("rich_3_axis"));
}

#[test]
fn deterministic_tie_breaking_by_weight_then_id() {
    let mut bb = Blackboard::new();
    bb.set("x", BlackboardValue::Float(0.5)).unwrap();

    // Actions intentionally inserted out of alphabetical order with identical scores.
    let set = UtilitySet {
        name: "ties".into(),
        policy: SelectionPolicy::HighestScore,
        use_compensation: true,
        commitment_override_margin: None,
        actions: vec![
            UtilityActionDef {
                id: "zebra".into(),
                weight: 1.0,
                inertia_bonus: 0.0,
                min_commitment_secs: 0.0,
                cooldown_secs: 0.0,
                considerations: vec![ConsiderationDef {
                    name: None,
                    input_key: "x".into(),
                    min: 0.0,
                    max: 1.0,
                    default_input: 0.0,
                    curve: ResponseCurve::linear(),
                    invert: false,
                }],
            },
            UtilityActionDef {
                id: "alpha".into(),
                weight: 1.0,
                inertia_bonus: 0.0,
                min_commitment_secs: 0.0,
                cooldown_secs: 0.0,
                considerations: vec![ConsiderationDef {
                    name: None,
                    input_key: "x".into(),
                    min: 0.0,
                    max: 1.0,
                    default_input: 0.0,
                    curve: ResponseCurve::linear(),
                    invert: false,
                }],
            },
            UtilityActionDef {
                id: "beta_heavy".into(),
                weight: 2.0,
                inertia_bonus: 0.0,
                min_commitment_secs: 0.0,
                cooldown_secs: 0.0,
                considerations: vec![ConsiderationDef {
                    name: None,
                    input_key: "x".into(),
                    min: 0.0,
                    max: 2.0, // norm = 0.25 * weight 2.0 = 0.50 (exact tie with alpha/zebra!)
                    default_input: 0.0,
                    curve: ResponseCurve::linear(),
                    invert: false,
                }],
            },
        ],
    };

    let mut brain = UtilityBrain::new(set, 7);
    let d = brain.select(&bb, 0.1);
    // Exact score 0.5 tie: higher weight (beta_heavy) wins first, then alpha beats zebra!
    let order: Vec<&str> = d.breakdowns.iter().map(|b| b.action_id.as_str()).collect();
    assert_eq!(order, vec!["beta_heavy", "alpha", "zebra"]);
    assert_eq!(d.selected_action.as_deref(), Some("beta_heavy"));
}

#[test]
fn inertia_and_commitment_hysteresis_and_veto_break() {
    let set = UtilitySet {
        name: "hysteresis".into(),
        policy: SelectionPolicy::HighestScore,
        use_compensation: true,
        commitment_override_margin: Some(0.4),
        actions: vec![
            UtilityActionDef {
                id: "attack".into(),
                weight: 1.0,
                inertia_bonus: 0.15,
                min_commitment_secs: 1.0,
                cooldown_secs: 0.0,
                considerations: vec![ConsiderationDef {
                    name: None,
                    input_key: "attack_desire".into(),
                    min: 0.0,
                    max: 1.0,
                    default_input: 0.0,
                    curve: ResponseCurve::linear(),
                    invert: false,
                }],
            },
            UtilityActionDef {
                id: "retreat".into(),
                weight: 1.0,
                inertia_bonus: 0.15,
                min_commitment_secs: 0.0,
                cooldown_secs: 0.0,
                considerations: vec![ConsiderationDef {
                    name: None,
                    input_key: "retreat_desire".into(),
                    min: 0.0,
                    max: 1.0,
                    default_input: 0.0,
                    curve: ResponseCurve::linear(),
                    invert: false,
                }],
            },
        ],
    };

    let mut brain = UtilityBrain::new(set, 42);
    let mut bb = Blackboard::new();
    bb.set("attack_desire", BlackboardValue::Float(0.60))
        .unwrap();
    bb.set("retreat_desire", BlackboardValue::Float(0.50))
        .unwrap();

    // Tick 1: attack wins cleanly
    let d1 = brain.select(&bb, 0.1);
    assert_eq!(d1.selected_action.as_deref(), Some("attack"));

    // Tick 2: retreat rises slightly above attack (0.65 vs 0.60), still inside commitment
    bb.set("retreat_desire", BlackboardValue::Float(0.65))
        .unwrap();
    let d2 = brain.select(&bb, 0.5);
    assert_eq!(d2.selected_action.as_deref(), Some("attack"));
    assert!(matches!(d2.reason, SelectionReason::Committed { .. }));

    // Tick 3: commitment expires (0.5 + 0.6 = 1.1 >= 1.0), BUT inertia (+0.15 -> 0.75 vs 0.65) keeps attack!
    let d3 = brain.select(&bb, 0.6);
    assert_eq!(d3.selected_action.as_deref(), Some("attack"));
    assert_eq!(d3.reason, SelectionReason::HighestScore);

    // Tick 4: retreat overcomes inertia (0.85 > 0.75) -> switches to retreat!
    bb.set("retreat_desire", BlackboardValue::Float(0.85))
        .unwrap();
    let d4 = brain.select(&bb, 0.1);
    assert_eq!(d4.selected_action.as_deref(), Some("retreat"));

    // Now test veto breaking commitment immediately:
    bb.set("attack_desire", BlackboardValue::Float(0.95))
        .unwrap();
    bb.set("retreat_desire", BlackboardValue::Float(0.20))
        .unwrap();
    assert_eq!(
        brain.select(&bb, 0.1).selected_action.as_deref(),
        Some("attack")
    );
    // Hard veto on attack (0.0) breaks its 1.0s commitment immediately!
    bb.set("attack_desire", BlackboardValue::Float(0.0))
        .unwrap();
    let d_veto = brain.select(&bb, 0.1);
    assert_eq!(d_veto.selected_action.as_deref(), Some("retreat"));
    let atk_bd = d_veto
        .breakdowns
        .iter()
        .find(|b| b.action_id == "attack")
        .unwrap();
    assert_eq!(atk_bd.inertia_applied, 0.0);
    assert!(atk_bd.vetoed_by.is_some());
}

#[test]
fn weighted_random_is_deterministic_for_seed_and_tracks_weights() {
    let make_set = || UtilitySet {
        name: "weighted".into(),
        policy: SelectionPolicy::WeightedRandom {
            top_k: Some(2),
            temperature: 1.0,
            min_score: 0.05,
        },
        use_compensation: true,
        commitment_override_margin: None,
        actions: vec![
            UtilityActionDef {
                id: "heavy".into(),
                weight: 0.8,
                inertia_bonus: 0.0,
                min_commitment_secs: 0.0,
                cooldown_secs: 0.0,
                considerations: vec![],
            },
            UtilityActionDef {
                id: "light".into(),
                weight: 0.2,
                inertia_bonus: 0.0,
                min_commitment_secs: 0.0,
                cooldown_secs: 0.0,
                considerations: vec![],
            },
            UtilityActionDef {
                id: "excluded_by_top_k".into(),
                weight: 0.1,
                inertia_bonus: 0.0,
                min_commitment_secs: 0.0,
                cooldown_secs: 0.0,
                considerations: vec![],
            },
        ],
    };

    let bb = Blackboard::new();
    let mut b1 = UtilityBrain::new(make_set(), 9001);
    let mut b2 = UtilityBrain::new(make_set(), 9001);

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for _ in 0..500 {
        let d1 = b1.select(&bb, 0.1);
        let d2 = b2.select(&bb, 0.1);
        assert_eq!(d1.selected_action, d2.selected_action);
        assert_eq!(d1.reason, d2.reason);
        *counts.entry(d1.selected_action.unwrap()).or_default() += 1;
    }

    assert!(!counts.contains_key("excluded_by_top_k"));
    let heavy = counts["heavy"];
    let light = counts["light"];
    assert!(
        heavy > 340 && heavy < 460,
        "expected ~80% heavy, got {heavy}/500"
    );
    assert!(
        light > 40 && light < 160,
        "expected ~20% light, got {light}/500"
    );
}
