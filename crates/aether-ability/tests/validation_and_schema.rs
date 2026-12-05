//! Data-load validation (`aether-diag` `AE-ABL-0001..0016`), sample pack, and JSON Schema tests.

use aether_ability::{
    ability_pack_schema, load_pack_from_str, validate_pack, AbilityDef, AbilityPack, AbilitySetDef,
    AbilitySetEntry, AbilityStepDef, AttributeDef, AttributeSetDef, CooldownDef, CurveDef,
    CurveInterp, CurveKeyframe, DerivedFormula, DerivedTerm, EffectDef, EffectDurationPolicy,
    EffectModifierDef, ExecutionRef, ExecutionRegistry, GameplayTag, GameplayTagContainer,
    InstancingPolicy, MagnitudeSpec, ModifierOp, PeriodicPolicy, StackingPolicy, StackingType,
    TagDecl, TagRequirements, ABILITY_PACK_SCHEMA_VERSION,
};
use aether_diag::{codes, Severity};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn minimal_valid_pack() -> AbilityPack {
    AbilityPack {
        schema_version: ABILITY_PACK_SCHEMA_VERSION,
        pack_id: "minimal_pack".into(),
        ticks_per_second: 60,
        strict_tags: true,
        tags: vec![TagDecl {
            tag: GameplayTag::parse("State.Alive").unwrap(),
            description: None,
        }],
        curves: vec![CurveDef {
            id: "c1".into(),
            interp: CurveInterp::Linear,
            keys: vec![
                CurveKeyframe { x: 1.0, y: 1.0 },
                CurveKeyframe { x: 2.0, y: 2.0 },
            ],
        }],
        attribute_sets: vec![AttributeSetDef {
            id: "Core".into(),
            attributes: vec![AttributeDef {
                id: "Health".into(),
                base_value: 100.0,
                min_value: Some(0.0),
                max_value: Some(100.0),
                min_attribute: None,
                max_attribute: None,
                clamp_base: true,
                derived: None,
            }],
        }],
        effects: vec![EffectDef {
            id: "eff.hit".into(),
            duration: EffectDurationPolicy::Instant,
            periodic: None,
            stacking: None,
            modifiers: vec![EffectModifierDef {
                attribute: "Health".into(),
                op: ModifierOp::Add,
                channel: 0,
                priority: 0,
                magnitude: MagnitudeSpec::ScalableFloat {
                    value: -10.0,
                    curve: Some("c1".into()),
                },
                scale_by_stacks: false,
                source_tags: TagRequirements::default(),
                target_tags: TagRequirements::default(),
            }],
            executions: vec![],
            asset_tags: GameplayTagContainer::new(),
            granted_tags: GameplayTagContainer::new(),
            application_tag_requirements: TagRequirements::default(),
            ongoing_tag_requirements: TagRequirements::default(),
            application_immunity_tags: GameplayTagContainer::new(),
            remove_effects_with_tags: GameplayTagContainer::new(),
            cue_tags: GameplayTagContainer::new(),
        }],
        abilities: vec![],
        ability_sets: vec![],
    }
}

fn assert_has_code(report: &aether_diag::Report, expected: &str) {
    assert!(!report.ok, "expected error report for {expected}");
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.code == expected && d.severity == Severity::Error),
        "expected diagnostic {expected}, got: {report}"
    );
}

#[test]
fn sample_fantasy_combat_pack_validates_cleanly() {
    let json = include_str!("../data/fantasy_combat.json");
    let reg = ExecutionRegistry::with_builtins();
    let pack = load_pack_from_str(json, Some("data/fantasy_combat.json"), Some(&reg))
        .expect("sample fantasy combat pack must pass all validation rules");
    assert_eq!(pack.pack_id, "fantasy_combat_sample");
    assert!(pack.effects.contains_key("effect.fireball_impact"));
    assert!(pack.effects.contains_key("effect.rejuvenation_hot"));
    assert!(pack.effects.contains_key("effect.arcane_shield_buff"));
    assert!(pack.abilities.contains_key("ability.fireball"));
    assert!(pack.ability_sets.contains_key("Archetype.FireMage"));
}

#[test]
fn validation_emits_all_registered_ae_abl_error_codes() {
    let reg = ExecutionRegistry::with_builtins();

    // AE-ABL-0001: malformed JSON
    let err = load_pack_from_str("{ not json", Some("bad.json"), Some(&reg)).unwrap_err();
    assert_has_code(&err, codes::ABL_PARSE.code);

    // AE-ABL-0002: unsupported schema_version
    let mut p = minimal_valid_pack();
    p.schema_version = 99;
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_SCHEMA_VERSION.code,
    );

    // AE-ABL-0003: invalid id
    let mut p = minimal_valid_pack();
    p.pack_id = "bad id with spaces!".into();
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_INVALID_ID.code,
    );

    // AE-ABL-0004: duplicate id
    let mut p = minimal_valid_pack();
    let dup = p.effects[0].clone();
    p.effects.push(dup);
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_DUPLICATE_ID.code,
    );

    // AE-ABL-0005: malformed hierarchical tag
    let mut p = minimal_valid_pack();
    p.tags.push(TagDecl {
        tag: GameplayTag::new_unchecked("Combat..Bad"),
        description: None,
    });
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_INVALID_TAG.code,
    );

    // AE-ABL-0006: unknown attribute
    let mut p = minimal_valid_pack();
    p.effects[0].modifiers[0].attribute = "DoesNotExist".into();
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_UNKNOWN_ATTRIBUTE.code,
    );

    // AE-ABL-0007: unknown effect reference
    let mut p = minimal_valid_pack();
    p.abilities.push(AbilityDef {
        id: "ab.bad_eff".into(),
        instancing: InstancingPolicy::NonInstanced,
        input_binding: None,
        cost_effect: Some("effect.missing".into()),
        attribute_costs: vec![],
        cooldown: None,
        ability_tags: GameplayTagContainer::new(),
        cancel_abilities_with_tag: GameplayTagContainer::new(),
        block_abilities_with_tag: GameplayTagContainer::new(),
        activation_owned_tags: GameplayTagContainer::new(),
        activation_required_tags: GameplayTagContainer::new(),
        activation_blocked_tags: GameplayTagContainer::new(),
        source_required_tags: GameplayTagContainer::new(),
        source_blocked_tags: GameplayTagContainer::new(),
        target_required_tags: GameplayTagContainer::new(),
        target_blocked_tags: GameplayTagContainer::new(),
        cancel_on_tags: GameplayTagContainer::new(),
        queue_window_ticks: 0,
        steps: vec![],
    });
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_UNKNOWN_EFFECT.code,
    );

    // AE-ABL-0008: unknown ability reference in ability set
    let mut p = minimal_valid_pack();
    p.ability_sets.push(AbilitySetDef {
        id: "Set.Bad".into(),
        attribute_sets: vec!["Core".into()],
        abilities: vec![AbilitySetEntry {
            ability_id: "ability.ghost".into(),
            level: 1,
        }],
        initial_tags: vec![],
    });
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_UNKNOWN_ABILITY.code,
    );

    // AE-ABL-0009: unregistered execution calculation
    let mut p = minimal_valid_pack();
    p.effects[0].executions.push(ExecutionRef {
        id: "custom.unregistered".into(),
        captures: vec![],
        params: BTreeMap::new(),
    });
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_UNKNOWN_EXECUTION.code,
    );

    // AE-ABL-0010: invalid attribute bounds (min > max)
    let mut p = minimal_valid_pack();
    p.attribute_sets[0].attributes[0].min_value = Some(200.0);
    p.attribute_sets[0].attributes[0].max_value = Some(50.0);
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_INVALID_ATTRIBUTE_BOUNDS.code,
    );

    // AE-ABL-0011: cyclic derived attributes
    let mut p = minimal_valid_pack();
    p.attribute_sets[0].attributes.push(AttributeDef {
        id: "A".into(),
        base_value: 0.0,
        min_value: None,
        max_value: None,
        min_attribute: None,
        max_attribute: None,
        clamp_base: false,
        derived: Some(DerivedFormula::Linear {
            bias: 0.0,
            terms: vec![DerivedTerm {
                attribute: "B".into(),
                coefficient: 1.0,
                use_base: false,
            }],
        }),
    });
    p.attribute_sets[0].attributes.push(AttributeDef {
        id: "B".into(),
        base_value: 0.0,
        min_value: None,
        max_value: None,
        min_attribute: None,
        max_attribute: None,
        clamp_base: false,
        derived: Some(DerivedFormula::Linear {
            bias: 0.0,
            terms: vec![DerivedTerm {
                attribute: "A".into(),
                coefficient: 1.0,
                use_base: false,
            }],
        }),
    });
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_DERIVED_CYCLE.code,
    );

    // AE-ABL-0012: instant effect with periodic/stacking
    let mut p = minimal_valid_pack();
    p.effects[0].periodic = Some(PeriodicPolicy {
        period_ticks: 10,
        execute_on_application: false,
    });
    p.effects[0].stacking = Some(StackingPolicy {
        kind: StackingType::AggregateBySource,
        limit: 0,
        duration_refresh: Default::default(),
        period_reset: Default::default(),
        expiration: Default::default(),
        overflow_effects: vec![],
        deny_overflow_application: false,
    });
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_INVALID_DURATION.code,
    );

    // AE-ABL-0013: non-monotonic curve
    let mut p = minimal_valid_pack();
    p.curves[0].keys = vec![
        CurveKeyframe { x: 5.0, y: 1.0 },
        CurveKeyframe { x: 2.0, y: 2.0 },
    ];
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_INVALID_CURVE.code,
    );

    // AE-ABL-0014: channel out of range (> 9)
    let mut p = minimal_valid_pack();
    p.effects[0].modifiers[0].channel = 12;
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_INVALID_MODIFIER.code,
    );

    // AE-ABL-0015: non_instanced ability with latent WaitTicks task + 0-tick simple cooldown
    let mut p = minimal_valid_pack();
    p.abilities.push(AbilityDef {
        id: "ab.bad_instancing".into(),
        instancing: InstancingPolicy::NonInstanced,
        input_binding: None,
        cost_effect: None,
        attribute_costs: vec![],
        cooldown: Some(CooldownDef::Simple {
            duration_ticks: 0,
            tags: GameplayTagContainer::new(),
        }),
        ability_tags: GameplayTagContainer::new(),
        cancel_abilities_with_tag: GameplayTagContainer::new(),
        block_abilities_with_tag: GameplayTagContainer::new(),
        activation_owned_tags: GameplayTagContainer::new(),
        activation_required_tags: GameplayTagContainer::new(),
        activation_blocked_tags: GameplayTagContainer::new(),
        source_required_tags: GameplayTagContainer::new(),
        source_blocked_tags: GameplayTagContainer::new(),
        target_required_tags: GameplayTagContainer::new(),
        target_blocked_tags: GameplayTagContainer::new(),
        cancel_on_tags: GameplayTagContainer::new(),
        queue_window_ticks: 0,
        steps: vec![AbilityStepDef::WaitTicks { ticks: 5 }],
    });
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_INVALID_ABILITY_DEF.code,
    );

    // AE-ABL-0016: undeclared tag in strict pack
    let mut p = minimal_valid_pack();
    p.effects[0]
        .asset_tags
        .insert(GameplayTag::parse("Status.TypoNotDeclared").unwrap());
    assert_has_code(
        &validate_pack(&p, None, Some(&reg)).unwrap_err(),
        codes::ABL_UNDECLARED_TAG.code,
    );
}

#[test]
fn docs_ability_pack_schema_matches_rust_types() {
    let schema = ability_pack_schema();
    let expected = serde_json::to_string_pretty(&schema).unwrap() + "\n";
    let path = repo_root().join("docs/ability/ability_pack.schema.json");
    if std::env::var_os("AETHER_WRITE_SCHEMAS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &expected).unwrap();
    }
    let on_disk = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert_eq!(
        on_disk, expected,
        "docs/ability/ability_pack.schema.json drifted; rerun with AETHER_WRITE_SCHEMAS=1"
    );
}
