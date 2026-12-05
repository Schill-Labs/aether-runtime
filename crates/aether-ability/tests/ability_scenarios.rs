//! End-to-end gameplay scenario tests for `aether-ability`.
//!
//! Covers hierarchical tags, attribute channels/clamping/derived formulas, damage/heal/shield/DoT/HoT,
//! stacking policies, snapshot vs live capture, ongoing inhibition, custom pure-Rust executions,
//! ability costs/cooldowns/tag blocking/cancellation, instancing policies, queueing, and tasks.

use aether_ability::{
    load_pack_from_str, validate_pack, AbilityCommand, AbilityDef, AbilityEvent, AbilityPack,
    AbilityRng, AbilityStepDef, AbilitySystem, ActivationFailureReason, ActivationOutcome,
    AttributeCaptureDef, AttributeCostDef, AttributeDef, AttributeSetDef, CancelReason,
    CaptureSource, CooldownDef, CurveDef, CurveInterp, CurveKeyframe, DerivedFormula, DerivedTerm,
    EffectBlockReason, EffectDef, EffectDurationPolicy, EffectModifierDef, EffectRemovalReason,
    EffectTarget, ExecutionCalculation, ExecutionContext, ExecutionModifier, ExecutionNotice,
    ExecutionOutput, ExecutionRef, ExecutionRegistry, GameplayTag, GameplayTagContainer,
    InstancingPolicy, MagnitudeSpec, ModifierOp, TagCountMap, TagQuery, TagRequirements,
    TagWaitKind, TargetingData, ABILITY_PACK_SCHEMA_VERSION, CHANNEL_BASE, CHANNEL_BUFF,
    CHANNEL_FINAL, CHANNEL_GEAR,
};
use std::collections::BTreeMap;

fn tag(s: &str) -> GameplayTag {
    GameplayTag::parse(s).expect("valid test tag")
}

fn tags(list: &[&str]) -> GameplayTagContainer {
    GameplayTagContainer::from_strs(list).expect("valid test tag list")
}

fn load_sample_system() -> AbilitySystem {
    let json = include_str!("../data/fantasy_combat.json");
    let reg = ExecutionRegistry::with_builtins();
    let pack = load_pack_from_str(json, Some("data/fantasy_combat.json"), Some(&reg))
        .expect("sample pack validates");
    AbilitySystem::new(pack, reg)
}

#[test]
fn hierarchical_tags_counts_and_queries() {
    let fire = tag("Combat.Damage.Fire");
    let dmg = tag("Combat.Damage");
    let combat = tag("Combat");
    let frost = tag("Combat.Damage.Frost");

    assert!(fire.matches(&fire));
    assert!(fire.matches(&dmg));
    assert!(fire.matches(&combat));
    assert!(!dmg.matches(&fire));
    assert!(!fire.matches(&frost));
    assert_eq!(fire.parent(), Some(dmg.clone()));
    assert_eq!(combat.parent(), None);
    assert_eq!(fire.depth(), 3);
    assert_eq!(
        fire.hierarchy(),
        vec![combat.clone(), dmg.clone(), fire.clone()]
    );

    // Prefix boundary: "Combat.DamageFire" must NOT match "Combat.Damage"
    let decoy = tag("Combat.DamageFire");
    assert!(!decoy.matches(&dmg));

    let container = tags(&["Combat.Damage.Fire", "Status.Burning"]);
    assert!(container.has_tag(&dmg));
    assert!(!container.has_tag_exact(&dmg));
    assert!(container.has_tag_exact(&fire));
    assert!(container.has_all(&tags(&["Combat", "Status"])));
    assert!(!container.has_all_exact(&tags(&["Combat", "Status"])));
    assert!(container.has_any(&tags(&["Combat.Damage", "State.Dead"])));
    assert!(container.has_none(&tags(&["Status.Stunned", "Combat.Damage.Frost"])));

    let query = TagQuery::And {
        queries: vec![
            TagQuery::Any {
                tags: tags(&["Combat.Damage.Fire", "Combat.Damage.Frost"]),
            },
            TagQuery::Not {
                query: Box::new(TagQuery::All {
                    tags: tags(&["Status.Immune"]),
                }),
            },
        ],
    };
    assert!(container.matches_query(&query));

    // Ref-counted tag map keeps parent active until all child refs drop to zero
    let mut map = TagCountMap::new();
    assert!(map.add(fire.clone(), 1).became_present());
    assert!(!map.add(fire.clone(), 1).became_present());
    map.add(frost.clone(), 1);
    assert_eq!(map.count_exact(&fire), 2);
    assert_eq!(map.count_matching(&dmg), 3);

    assert!(!map.remove(&fire, 1).became_absent());
    assert!(map.has_tag_exact(&fire));
    assert!(map.remove(&fire, 1).became_absent());
    assert!(!map.has_tag_exact(&fire));
    assert!(map.has_tag(&dmg)); // frost still active
    assert_eq!(map.count_matching(&dmg), 1);
    map.remove(&frost, 1);
    assert!(!map.has_tag(&dmg));
    assert!(map.is_empty());
}

#[test]
fn attribute_channels_ordering_clamping_and_derived_formulas() {
    let pack = AbilityPack {
        schema_version: ABILITY_PACK_SCHEMA_VERSION,
        pack_id: "attr_channel_test".into(),
        ticks_per_second: 60,
        strict_tags: false,
        tags: vec![],
        curves: vec![],
        attribute_sets: vec![AttributeSetDef {
            id: "Stats".into(),
            attributes: vec![
                AttributeDef {
                    id: "MaxHealth".into(),
                    base_value: 100.0,
                    min_value: Some(1.0),
                    max_value: Some(1000.0),
                    min_attribute: None,
                    max_attribute: None,
                    clamp_base: true,
                    derived: None,
                },
                AttributeDef {
                    id: "Health".into(),
                    base_value: 100.0,
                    min_value: Some(0.0),
                    max_value: None,
                    min_attribute: None,
                    max_attribute: Some("MaxHealth".into()),
                    clamp_base: true,
                    derived: None,
                },
                AttributeDef {
                    id: "HealthPct".into(),
                    base_value: 1.0,
                    min_value: Some(0.0),
                    max_value: Some(1.0),
                    min_attribute: None,
                    max_attribute: None,
                    clamp_base: false,
                    derived: Some(DerivedFormula::Ratio {
                        numerator: "Health".into(),
                        denominator: "MaxHealth".into(),
                        scale: 1.0,
                        zero_fallback: 0.0,
                    }),
                },
                AttributeDef {
                    id: "Power".into(),
                    base_value: 10.0,
                    min_value: Some(0.0),
                    max_value: None,
                    min_attribute: None,
                    max_attribute: None,
                    clamp_base: true,
                    derived: None,
                },
                AttributeDef {
                    id: "EffectiveScore".into(),
                    base_value: 0.0,
                    min_value: None,
                    max_value: None,
                    min_attribute: None,
                    max_attribute: None,
                    clamp_base: false,
                    derived: Some(DerivedFormula::Linear {
                        bias: 5.0,
                        terms: vec![DerivedTerm {
                            attribute: "Power".into(),
                            coefficient: 2.0,
                            use_base: false,
                        }],
                    }),
                },
            ],
        }],
        effects: vec![
            EffectDef {
                id: "buff.gear_flat".into(),
                duration: EffectDurationPolicy::Infinite,
                periodic: None,
                stacking: None,
                modifiers: vec![EffectModifierDef {
                    attribute: "Power".into(),
                    op: ModifierOp::Add,
                    channel: CHANNEL_BASE,
                    priority: 0,
                    magnitude: MagnitudeSpec::ScalableFloat {
                        value: 10.0,
                        curve: None,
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
            },
            EffectDef {
                id: "buff.gear_mult".into(),
                duration: EffectDurationPolicy::Infinite,
                periodic: None,
                stacking: None,
                modifiers: vec![EffectModifierDef {
                    attribute: "Power".into(),
                    op: ModifierOp::Multiply,
                    channel: CHANNEL_GEAR,
                    priority: 0,
                    magnitude: MagnitudeSpec::ScalableFloat {
                        value: 2.0,
                        curve: None,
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
            },
            EffectDef {
                id: "buff.post_flat".into(),
                duration: EffectDurationPolicy::Infinite,
                periodic: None,
                stacking: None,
                modifiers: vec![EffectModifierDef {
                    attribute: "Power".into(),
                    op: ModifierOp::Add,
                    channel: CHANNEL_BUFF,
                    priority: 0,
                    magnitude: MagnitudeSpec::ScalableFloat {
                        value: 5.0,
                        curve: None,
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
            },
            EffectDef {
                id: "buff.override_power".into(),
                duration: EffectDurationPolicy::Infinite,
                periodic: None,
                stacking: None,
                modifiers: vec![EffectModifierDef {
                    attribute: "Power".into(),
                    op: ModifierOp::Override,
                    channel: CHANNEL_FINAL,
                    priority: 10,
                    magnitude: MagnitudeSpec::ScalableFloat {
                        value: 77.0,
                        curve: None,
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
            },
            EffectDef {
                id: "buff.max_hp".into(),
                duration: EffectDurationPolicy::HasDuration { duration_ticks: 5 },
                periodic: None,
                stacking: None,
                modifiers: vec![EffectModifierDef {
                    attribute: "MaxHealth".into(),
                    op: ModifierOp::Add,
                    channel: CHANNEL_BUFF,
                    priority: 0,
                    magnitude: MagnitudeSpec::ScalableFloat {
                        value: 50.0,
                        curve: None,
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
            },
        ],
        abilities: vec![],
        ability_sets: vec![],
    };

    let validated = validate_pack(&pack, None, None).expect("pack valid");
    let mut sys = AbilitySystem::with_builtins(validated);
    let mut rng = AbilityRng::from_seed(1);

    sys.spawn_actor(1, &["Stats".into()], &[], &[]);
    assert_eq!(sys.attribute_current(1, "EffectiveScore"), Some(25.0)); // 5 + 2*10

    // Apply in scrambled order (channel 2, channel 1, channel 0): channel order MUST still be 0 -> 1 -> 2!
    sys.apply_effect(1, 1, "buff.post_flat", 1, BTreeMap::new(), &mut rng);
    sys.apply_effect(1, 1, "buff.gear_mult", 1, BTreeMap::new(), &mut rng);
    sys.apply_effect(1, 1, "buff.gear_flat", 1, BTreeMap::new(), &mut rng);

    // Channel 0: 10 + 10 = 20 -> Channel 1: 20 * 2 = 40 -> Channel 2: 40 + 5 = 45
    assert_eq!(sys.attribute_current(1, "Power"), Some(45.0));
    assert_eq!(sys.attribute_base(1, "Power"), Some(10.0));
    assert_eq!(sys.attribute_current(1, "EffectiveScore"), Some(95.0)); // 5 + 2*45

    // Override in channel 9 replaces entire pipeline
    let ov_handle = sys
        .apply_effect(1, 1, "buff.override_power", 1, BTreeMap::new(), &mut rng)
        .expect("infinite handle");
    assert_eq!(sys.attribute_current(1, "Power"), Some(77.0));
    assert_eq!(sys.attribute_current(1, "EffectiveScore"), Some(159.0));

    // Removing override restores channel pipeline cleanly and emits AttributeChangeEvent
    sys.drain_events();
    sys.remove_effect(1, ov_handle, EffectRemovalReason::Manual, &mut rng);
    assert_eq!(sys.attribute_current(1, "Power"), Some(45.0));
    let events = sys.drain_events();
    assert!(events.iter().any(|e| matches!(
        e,
        AbilityEvent::AttributeChanged(c)
        if c.attribute == "Power" && c.old_current == 77.0 && c.new_current == 45.0
    )));

    // Dynamic MaxHealth clamping & phantom HP prevention on buff expiry:
    sys.apply_effect(1, 1, "buff.max_hp", 1, BTreeMap::new(), &mut rng);
    assert_eq!(sys.attribute_current(1, "MaxHealth"), Some(150.0));
    sys.set_attribute_base(1, "Health", 140.0);
    assert_eq!(sys.attribute_current(1, "Health"), Some(140.0));
    assert!((sys.attribute_current(1, "HealthPct").unwrap() - (140.0 / 150.0)).abs() < 1e-12);

    // Step 5 ticks -> buff.max_hp expires -> MaxHealth returns to 100 -> Health base & current clamp to 100!
    for _ in 0..5 {
        sys.step(&[], &mut rng);
    }
    assert_eq!(sys.attribute_current(1, "MaxHealth"), Some(100.0));
    assert_eq!(sys.attribute_current(1, "Health"), Some(100.0));
    assert_eq!(sys.attribute_base(1, "Health"), Some(100.0));
    assert_eq!(sys.attribute_current(1, "HealthPct"), Some(1.0));
}

#[test]
fn damage_shield_armor_hot_and_montage_event_fireball() {
    let mut sys = load_sample_system();
    let mut rng = AbilityRng::from_seed(42);

    let mage = 1;
    let knight = 2;
    sys.spawn_actor(
        mage,
        &["CombatSet".into()],
        &[tag("State.Alive")],
        &[("ability.fireball".into(), 1)],
    );
    sys.spawn_actor(
        knight,
        &["CombatSet".into()],
        &[tag("State.Alive")],
        &[
            ("ability.arcane_shield".into(), 1),
            ("ability.rejuvenation".into(), 1),
        ],
    );
    // Deterministic non-crit check first (set crit chance 0)
    sys.set_attribute_base(mage, "Combat.CritChance", 0.0);

    // Knight casts Arcane Shield: Mana 100 -> 75, Shield 0 -> 40 + 0.5*40 = 60, Armor 25 -> 50
    let outcome = sys.activate_by_input(knight, "Input.Skill3", TargetingData::SelfOnly, &mut rng);
    assert_eq!(outcome, ActivationOutcome::Activated(None)); // NonInstanced
    assert_eq!(sys.attribute_current(knight, "Combat.Mana"), Some(75.0));
    assert_eq!(sys.attribute_current(knight, "Combat.Shield"), Some(60.0));
    assert_eq!(sys.attribute_current(knight, "Combat.Armor"), Some(50.0));
    assert!(sys.has_tag(knight, &tag("Buff.ArcaneShield")));

    // Mage activates Fireball via input binding -> suspends on WaitForEvent("Montage.Fireball.Release")
    let cast = sys.activate_by_input(
        mage,
        "Input.Skill1",
        TargetingData::SingleTarget { target: knight },
        &mut rng,
    );
    assert!(matches!(cast, ActivationOutcome::Activated(Some(_))));
    assert!(sys.has_tag(mage, &tag("State.Casting.Fire")));
    // Cost has NOT been committed yet because Commit step follows WaitForEvent!
    assert_eq!(sys.attribute_current(mage, "Combat.Mana"), Some(100.0));

    // Deliver montage release event -> commits Mana (100 -> 75), starts 60-tick cooldown, hits knight
    sys.drain_events();
    let woken = sys.send_gameplay_event(mage, &tag("Montage.Fireball.Release"), &mut rng);
    assert_eq!(woken, 1);
    assert!(!sys.has_tag(mage, &tag("State.Casting.Fire")));
    assert_eq!(sys.attribute_current(mage, "Combat.Mana"), Some(75.0));
    assert_eq!(sys.cooldown_remaining(mage, "ability.fireball"), 60);
    assert!(sys.has_tag(mage, &tag("Cooldown.Fireball")));
    assert!(sys.has_tag(knight, &tag("Status.Burning")));

    // Math check: raw = 35 + 40 * 0.75 = 65. Armor = 50 -> mitigation = 50/150 = 1/3 -> post_armor = 65 * 2/3 = 43.3333...
    // Shield was 60 -> absorbs all 43.3333..., Health stays 200.0, Shield becomes 16.6666...
    let expected_post_armor = 65.0 * (1.0 - 50.0 / 150.0);
    assert_eq!(sys.attribute_current(knight, "Combat.Health"), Some(200.0));
    assert!(
        (sys.attribute_current(knight, "Combat.Shield").unwrap() - (60.0 - expected_post_armor))
            .abs()
            < 1e-9
    );

    // Advance 60 ticks: Ignite DoT ticks at 20, 40, 60 (10 dmg each: 6 + 40*0.1 = 10, ignores armor, breaks shield then damages HP)
    for _ in 0..60 {
        sys.step(&[], &mut rng);
    }
    assert!(!sys.has_tag(knight, &tag("Status.Burning")));
    assert_eq!(sys.cooldown_remaining(mage, "ability.fireball"), 0);
    // Remaining shield (16.666...) absorbs tick 1 (10) and 6.666... of tick 2, leaving 3.333... HP dmg on tick 2 + 10 on tick 3 = 13.333... HP lost!
    let expected_hp = 200.0 - (30.0 - (60.0 - expected_post_armor));
    assert!((sys.attribute_current(knight, "Combat.Health").unwrap() - expected_hp).abs() < 1e-9);
    assert_eq!(sys.attribute_current(knight, "Combat.Shield"), Some(0.0));

    // Knight casts Rejuvenation HoT (executes immediately on application: +12 HP!)
    let hp_before_hot = sys.attribute_current(knight, "Combat.Health").unwrap();
    sys.activate_ability(
        knight,
        "ability.rejuvenation",
        TargetingData::SingleTarget { target: knight },
        &mut rng,
    );
    assert_eq!(
        sys.attribute_current(knight, "Combat.Health"),
        Some((hp_before_hot + 12.0).min(200.0))
    );
    // Advance 15 ticks for next periodic tick -> back to full 200 HP!
    for _ in 0..15 {
        sys.step(&[], &mut rng);
    }
    assert_eq!(sys.attribute_current(knight, "Combat.Health"), Some(200.0));
}

#[test]
fn stacking_source_vs_target_caps_overflow_extend_and_decay() {
    let mut sys = load_sample_system();
    let mut rng = AbilityRng::from_seed(99);

    let rogue_a = 1;
    let rogue_b = 2;
    let dummy = 3;
    for id in [rogue_a, rogue_b, dummy] {
        sys.spawn_actor(id, &["CombatSet".into()], &[tag("State.Alive")], &[]);
    }

    // 1. AggregateBySource (`effect.crippling_poison`, cap 3, overflow triggers 30 dmg `effect.poison_overflow_burst`)
    let h_a1 = sys
        .apply_effect(
            rogue_a,
            dummy,
            "effect.crippling_poison",
            1,
            BTreeMap::new(),
            &mut rng,
        )
        .unwrap();
    let h_b1 = sys
        .apply_effect(
            rogue_b,
            dummy,
            "effect.crippling_poison",
            1,
            BTreeMap::new(),
            &mut rng,
        )
        .unwrap();
    // Different sources produce distinct stack handles!
    assert_ne!(h_a1, h_b1);

    // Rogue A stacks to 2, then 3 (same handle!)
    assert_eq!(
        sys.apply_effect(
            rogue_a,
            dummy,
            "effect.crippling_poison",
            1,
            BTreeMap::new(),
            &mut rng
        ),
        Some(h_a1)
    );
    assert_eq!(
        sys.apply_effect(
            rogue_a,
            dummy,
            "effect.crippling_poison",
            1,
            BTreeMap::new(),
            &mut rng
        ),
        Some(h_a1)
    );
    assert_eq!(sys.actor(dummy).unwrap().active_effects[&h_a1].stacks, 3);
    assert_eq!(sys.actor(dummy).unwrap().active_effects[&h_b1].stacks, 1);

    // 4th application from Rogue A hits cap 3 -> triggers `effect.poison_overflow_burst` (-30 HP)!
    sys.drain_events();
    sys.apply_effect(
        rogue_a,
        dummy,
        "effect.crippling_poison",
        1,
        BTreeMap::new(),
        &mut rng,
    );
    let events = sys.drain_events();
    assert!(events.iter().any(
        |e| matches!(e, AbilityEvent::EffectOverflow { handle, stacks: 3, .. } if *handle == h_a1)
    ));
    assert_eq!(sys.attribute_current(dummy, "Combat.Health"), Some(170.0));

    // 2. AggregateByTarget + ExtendByDuration(max 90) + RemoveSingleStackAndRefresh (`effect.rejuvenation_hot`)
    // Both rogue_a and rogue_b apply rejuvenation to dummy -> share ONE handle!
    let r1 = sys
        .apply_effect(
            rogue_a,
            dummy,
            "effect.rejuvenation_hot",
            1,
            BTreeMap::new(),
            &mut rng,
        )
        .unwrap();
    let r2 = sys
        .apply_effect(
            rogue_b,
            dummy,
            "effect.rejuvenation_hot",
            1,
            BTreeMap::new(),
            &mut rng,
        )
        .unwrap();
    assert_eq!(r1, r2);
    let active_hot = &sys.actor(dummy).unwrap().active_effects[&r1];
    assert_eq!(active_hot.stacks, 2);
    // Duration 60 + 60 = 120, clamped to max_duration_ticks = 90!
    assert_eq!(active_hot.remaining_ticks(sys.tick()), Some(90));

    // Step 90 ticks -> RemoveSingleStackAndRefresh drops stacks 2 -> 1 and refreshes duration to 60!
    for _ in 0..90 {
        sys.step(&[], &mut rng);
    }
    let after_decay = &sys.actor(dummy).unwrap().active_effects[&r1];
    assert_eq!(after_decay.stacks, 1);
    assert_eq!(after_decay.remaining_ticks(sys.tick()), Some(60));

    // Step 60 more ticks -> final stack expires completely
    for _ in 0..60 {
        sys.step(&[], &mut rng);
    }
    assert!(!sys.actor(dummy).unwrap().active_effects.contains_key(&r1));
}

#[test]
fn attribute_capture_snapshot_vs_live_and_ongoing_inhibition() {
    let pack = AbilityPack {
        schema_version: ABILITY_PACK_SCHEMA_VERSION,
        pack_id: "capture_inhibit".into(),
        ticks_per_second: 60,
        strict_tags: false,
        tags: vec![],
        curves: vec![CurveDef {
            id: "identity".into(),
            interp: CurveInterp::Linear,
            keys: vec![
                CurveKeyframe { x: 0.0, y: 0.0 },
                CurveKeyframe { x: 200.0, y: 200.0 },
            ],
        }],
        attribute_sets: vec![AttributeSetDef {
            id: "S".into(),
            attributes: vec![
                AttributeDef {
                    id: "SpellPower".into(),
                    base_value: 20.0,
                    min_value: Some(0.0),
                    max_value: None,
                    min_attribute: None,
                    max_attribute: None,
                    clamp_base: true,
                    derived: None,
                },
                AttributeDef {
                    id: "BonusSnap".into(),
                    base_value: 0.0,
                    min_value: None,
                    max_value: None,
                    min_attribute: None,
                    max_attribute: None,
                    clamp_base: false,
                    derived: None,
                },
                AttributeDef {
                    id: "BonusLive".into(),
                    base_value: 0.0,
                    min_value: None,
                    max_value: None,
                    min_attribute: None,
                    max_attribute: None,
                    clamp_base: false,
                    derived: None,
                },
            ],
        }],
        effects: vec![
            EffectDef {
                id: "aura.snap".into(),
                duration: EffectDurationPolicy::Infinite,
                periodic: None,
                stacking: None,
                modifiers: vec![EffectModifierDef {
                    attribute: "BonusSnap".into(),
                    op: ModifierOp::Add,
                    channel: 0,
                    priority: 0,
                    magnitude: MagnitudeSpec::AttributeBased {
                        capture: AttributeCaptureDef {
                            attribute: "SpellPower".into(),
                            source: CaptureSource::Source,
                            snapshot: true,
                            use_base: false,
                        },
                        coefficient: 1.5,
                        pre_multiply_add: 0.0,
                        post_multiply_add: 0.0,
                        curve: Some("identity".into()),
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
            },
            EffectDef {
                id: "aura.live_gated".into(),
                duration: EffectDurationPolicy::Infinite,
                periodic: None,
                stacking: None,
                modifiers: vec![EffectModifierDef {
                    attribute: "BonusLive".into(),
                    op: ModifierOp::Add,
                    channel: 0,
                    priority: 0,
                    magnitude: MagnitudeSpec::AttributeBased {
                        capture: AttributeCaptureDef {
                            attribute: "SpellPower".into(),
                            source: CaptureSource::Source,
                            snapshot: false,
                            use_base: false,
                        },
                        coefficient: 2.0,
                        pre_multiply_add: 0.0,
                        post_multiply_add: 0.0,
                        curve: None,
                    },
                    scale_by_stacks: false,
                    source_tags: TagRequirements::default(),
                    target_tags: TagRequirements::default(),
                }],
                executions: vec![],
                asset_tags: GameplayTagContainer::new(),
                granted_tags: tags(&["Buff.Empowered"]),
                application_tag_requirements: TagRequirements::default(),
                ongoing_tag_requirements: TagRequirements {
                    require_tags: tags(&["State.InAuraRange"]),
                    blocked_tags: GameplayTagContainer::new(),
                    query: None,
                    exact: false,
                },
                application_immunity_tags: GameplayTagContainer::new(),
                remove_effects_with_tags: GameplayTagContainer::new(),
                cue_tags: GameplayTagContainer::new(),
            },
        ],
        abilities: vec![],
        ability_sets: vec![],
    };

    let validated = validate_pack(&pack, None, None).expect("pack valid");
    let mut sys = AbilitySystem::with_builtins(validated);
    let mut rng = AbilityRng::from_seed(7);

    let caster = 1;
    let ally = 2;
    sys.spawn_actor(caster, &["S".into()], &[], &[]);
    sys.spawn_actor(ally, &["S".into()], &[tag("State.InAuraRange")], &[]);

    sys.apply_effect(caster, ally, "aura.snap", 1, BTreeMap::new(), &mut rng);
    sys.apply_effect(
        caster,
        ally,
        "aura.live_gated",
        1,
        BTreeMap::new(),
        &mut rng,
    );

    assert_eq!(sys.attribute_current(ally, "BonusSnap"), Some(30.0)); // 20 * 1.5
    assert_eq!(sys.attribute_current(ally, "BonusLive"), Some(40.0)); // 20 * 2.0
    assert!(sys.has_tag(ally, &tag("Buff.Empowered")));

    // Double caster's SpellPower from 20 -> 40 and step once
    sys.step(
        &[AbilityCommand::SetAttributeBase {
            actor: caster,
            attribute: "SpellPower".into(),
            value: 40.0,
        }],
        &mut rng,
    );
    // Snapshot stayed frozen at 30.0, live updated to 80.0!
    assert_eq!(sys.attribute_current(ally, "BonusSnap"), Some(30.0));
    assert_eq!(sys.attribute_current(ally, "BonusLive"), Some(80.0));

    // Ally leaves aura range -> ongoing_tag_requirements inhibit aura.live_gated!
    sys.remove_loose_tag(ally, &tag("State.InAuraRange"), 1, &mut rng);
    assert_eq!(sys.attribute_current(ally, "BonusLive"), Some(0.0));
    assert!(!sys.has_tag(ally, &tag("Buff.Empowered")));

    // Ally re-enters aura range -> aura un-inhibits automatically!
    sys.add_loose_tag(ally, tag("State.InAuraRange"), 1, &mut rng);
    assert_eq!(sys.attribute_current(ally, "BonusLive"), Some(80.0));
    assert!(sys.has_tag(ally, &tag("Buff.Empowered")));
}

struct IgniteOnCritExec;

impl ExecutionCalculation for IgniteOnCritExec {
    fn id(&self) -> &str {
        "custom.ignite_on_crit"
    }

    fn execute(&self, ctx: &ExecutionContext<'_>, rng: &mut AbilityRng) -> ExecutionOutput {
        let base = ctx.param("damage").unwrap_or(10.0);
        let crit = rng.chance(ctx.param("crit_prob").unwrap_or(1.0));
        let final_dmg = if crit { base * 2.0 } else { base };
        let mut triggered = Vec::new();
        if crit {
            triggered.push("effect.ignite_dot".to_string());
        }
        ExecutionOutput {
            modifiers: vec![ExecutionModifier {
                attribute: "Combat.Health".into(),
                op: ModifierOp::Add,
                magnitude: -final_dmg,
            }],
            triggered_effects: triggered,
            notices: vec![ExecutionNotice {
                kind: "custom_fire".into(),
                amount: final_dmg,
                absorbed: 0.0,
                is_crit: crit,
                tags: ctx.effect_tags.clone(),
            }],
        }
    }
}

#[test]
fn custom_execution_registry_and_triggered_chain() {
    let mut reg = ExecutionRegistry::with_builtins();
    reg.register(Box::new(IgniteOnCritExec));

    let mut pack: AbilityPack =
        serde_json::from_str(include_str!("../data/fantasy_combat.json")).unwrap();
    pack.effects.push(EffectDef {
        id: "effect.pyroblast_crit".into(),
        duration: EffectDurationPolicy::Instant,
        periodic: None,
        stacking: None,
        modifiers: vec![],
        executions: vec![ExecutionRef {
            id: "custom.ignite_on_crit".into(),
            captures: vec![],
            params: BTreeMap::from([("damage".into(), 25.0), ("crit_prob".into(), 1.0)]),
        }],
        asset_tags: tags(&["Combat.Damage.Fire"]),
        granted_tags: GameplayTagContainer::new(),
        application_tag_requirements: TagRequirements::default(),
        ongoing_tag_requirements: TagRequirements::default(),
        application_immunity_tags: GameplayTagContainer::new(),
        remove_effects_with_tags: GameplayTagContainer::new(),
        cue_tags: GameplayTagContainer::new(),
    });

    let validated = validate_pack(&pack, None, Some(&reg)).expect("valid with custom exec");
    let mut sys = AbilitySystem::new(validated, reg);
    let mut rng = AbilityRng::from_seed(5);
    sys.spawn_actor(1, &["CombatSet".into()], &[], &[]);
    sys.spawn_actor(2, &["CombatSet".into()], &[], &[]);

    sys.apply_effect(1, 2, "effect.pyroblast_crit", 1, BTreeMap::new(), &mut rng);
    assert_eq!(sys.attribute_current(2, "Combat.Health"), Some(150.0)); // 200 - 25*2
    assert!(sys.has_tag(2, &tag("Status.Burning"))); // chained trigger applied!

    // Immunity blocks fire effects cleanly
    sys.add_loose_tag(2, tag("Status.Immune.Fire"), 1, &mut rng);
    sys.drain_events();
    sys.apply_effect(1, 2, "effect.fireball_impact", 1, BTreeMap::new(), &mut rng);
    let evs = sys.drain_events();
    assert!(evs.iter().any(|e| matches!(
        e,
        AbilityEvent::EffectBlocked {
            reason: EffectBlockReason::Immune,
            ..
        }
    )));
}

#[test]
fn cost_cooldown_tag_blocking_stun_cancel_queueing_and_tasks() {
    let mut sys = load_sample_system();
    let mut rng = AbilityRng::from_seed(123);

    let mage = 1;
    let warrior = 2;
    sys.spawn_actor(
        mage,
        &["CombatSet".into()],
        &[tag("State.Alive")],
        &[
            ("ability.fireball".into(), 1),
            ("ability.cleanse".into(), 1),
        ],
    );
    sys.spawn_actor(
        warrior,
        &["CombatSet".into()],
        &[tag("State.Alive")],
        &[("ability.stun_slam".into(), 1)],
    );

    // 1. Tag blocking: Silenced blocks Fireball
    sys.add_loose_tag(mage, tag("Status.Silenced"), 1, &mut rng);
    let res = sys.activate_ability(
        mage,
        "ability.fireball",
        TargetingData::SingleTarget { target: warrior },
        &mut rng,
    );
    assert_eq!(
        res,
        ActivationOutcome::Failed(ActivationFailureReason::BlockedByTags)
    );
    sys.remove_loose_tag(mage, &tag("Status.Silenced"), 1, &mut rng);

    // 2. Insufficient cost blocks Fireball
    sys.set_attribute_base(mage, "Combat.Mana", 10.0);
    let res = sys.activate_ability(
        mage,
        "ability.fireball",
        TargetingData::SingleTarget { target: warrior },
        &mut rng,
    );
    assert!(matches!(
        res,
        ActivationOutcome::Failed(ActivationFailureReason::InsufficientCost { .. })
    ));
    sys.set_attribute_base(mage, "Combat.Mana", 100.0);

    // 3. Stun cancels active Fireball mid-cast via `cancel_on_tags` AND WaitTicks task on StunSlam!
    let fb_out = sys.activate_ability(
        mage,
        "ability.fireball",
        TargetingData::SingleTarget { target: warrior },
        &mut rng,
    );
    let fb_inst = match fb_out {
        ActivationOutcome::Activated(Some(id)) => id,
        other => panic!("expected instanced activation, got {other:?}"),
    };
    assert!(sys.has_tag(mage, &tag("State.Casting.Fire")));

    // Warrior starts StunSlam (WaitTicks = 3)
    sys.activate_ability(
        warrior,
        "ability.stun_slam",
        TargetingData::SingleTarget { target: mage },
        &mut rng,
    );
    // Tick 1 & 2: still winding up
    sys.step(&[], &mut rng);
    sys.step(&[], &mut rng);
    assert!(!sys.has_tag(mage, &tag("Status.Stunned")));
    assert!(sys.has_tag(mage, &tag("State.Casting.Fire")));

    // Tick 3: StunSlam WaitTicks finishes -> applies Stun -> automatically cancels Fireball!
    let evs = sys.step(&[], &mut rng);
    assert!(sys.has_tag(mage, &tag("Status.Stunned")));
    assert!(!sys.has_tag(mage, &tag("State.Casting.Fire")));
    assert!(evs.iter().any(|e| matches!(
        e,
        AbilityEvent::AbilityCancelled {
            instance_id,
            reason: CancelReason::CancelledByTag,
            ..
        } if *instance_id == fb_inst
    )));

    // Cleanse removes Stun debuff!
    sys.activate_ability(mage, "ability.cleanse", TargetingData::SelfOnly, &mut rng);
    assert!(!sys.has_tag(mage, &tag("Status.Stunned")));

    // 4. Input queueing (`queue_window_ticks = 12` on Fireball):
    // Cast & release Fireball to put it on 60-tick cooldown
    sys.activate_ability(
        mage,
        "ability.fireball",
        TargetingData::SingleTarget { target: warrior },
        &mut rng,
    );
    sys.send_gameplay_event(mage, &tag("Montage.Fireball.Release"), &mut rng);
    assert_eq!(sys.cooldown_remaining(mage, "ability.fireball"), 60);

    // Advance 55 ticks (5 ticks remaining on cooldown), then press Fireball -> gets QUEUED!
    for _ in 0..55 {
        sys.step(&[], &mut rng);
    }
    assert_eq!(sys.cooldown_remaining(mage, "ability.fireball"), 5);
    let q = sys.activate_ability(
        mage,
        "ability.fireball",
        TargetingData::SingleTarget { target: warrior },
        &mut rng,
    );
    assert!(matches!(q, ActivationOutcome::Queued(_)));

    // Advance 5 ticks -> on exact tick cooldown expires, queued Fireball auto-activates!
    for _ in 0..5 {
        sys.step(&[], &mut rng);
    }
    assert!(sys.has_tag(mage, &tag("State.Casting.Fire")));
}

#[test]
fn instanced_per_execution_concurrent_and_wait_for_tag_task() {
    let pack = AbilityPack {
        schema_version: ABILITY_PACK_SCHEMA_VERSION,
        pack_id: "instancing_and_tasks".into(),
        ticks_per_second: 60,
        strict_tags: false,
        tags: vec![],
        curves: vec![],
        attribute_sets: vec![AttributeSetDef {
            id: "S".into(),
            attributes: vec![AttributeDef {
                id: "Charges".into(),
                base_value: 0.0,
                min_value: None,
                max_value: None,
                min_attribute: None,
                max_attribute: None,
                clamp_base: false,
                derived: None,
            }],
        }],
        effects: vec![EffectDef {
            id: "eff.add_charge".into(),
            duration: EffectDurationPolicy::Instant,
            periodic: None,
            stacking: None,
            modifiers: vec![EffectModifierDef {
                attribute: "Charges".into(),
                op: ModifierOp::Add,
                channel: 0,
                priority: 0,
                magnitude: MagnitudeSpec::ScalableFloat {
                    value: 1.0,
                    curve: None,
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
        abilities: vec![
            AbilityDef {
                id: "ab.concurrent_wait_tag".into(),
                instancing: InstancingPolicy::InstancedPerExecution,
                input_binding: None,
                cost_effect: None,
                attribute_costs: vec![],
                cooldown: None,
                ability_tags: tags(&["Ability.Trap"]),
                cancel_abilities_with_tag: GameplayTagContainer::new(),
                block_abilities_with_tag: GameplayTagContainer::new(),
                activation_owned_tags: tags(&["State.Armed"]),
                activation_required_tags: GameplayTagContainer::new(),
                activation_blocked_tags: GameplayTagContainer::new(),
                source_required_tags: GameplayTagContainer::new(),
                source_blocked_tags: GameplayTagContainer::new(),
                target_required_tags: GameplayTagContainer::new(),
                target_blocked_tags: GameplayTagContainer::new(),
                cancel_on_tags: GameplayTagContainer::new(),
                queue_window_ticks: 0,
                steps: vec![
                    AbilityStepDef::WaitForTag {
                        tag: tag("Trigger.Detonate"),
                        event: TagWaitKind::Added,
                        timeout_ticks: Some(20),
                    },
                    AbilityStepDef::ApplyEffects {
                        target: EffectTarget::SelfActor,
                        effects: vec!["eff.add_charge".into()],
                        set_by_caller: BTreeMap::new(),
                    },
                ],
            },
            AbilityDef {
                id: "ab.cost_and_cancel".into(),
                instancing: InstancingPolicy::NonInstanced,
                input_binding: None,
                cost_effect: None,
                attribute_costs: vec![AttributeCostDef {
                    attribute: "Charges".into(),
                    amount: MagnitudeSpec::ScalableFloat {
                        value: 1.0,
                        curve: None,
                    },
                }],
                cooldown: Some(CooldownDef::Simple {
                    duration_ticks: 5,
                    tags: tags(&["Cooldown.Cancel"]),
                }),
                ability_tags: tags(&["Ability.Reset"]),
                cancel_abilities_with_tag: tags(&["Ability.Trap"]),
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
            },
        ],
        ability_sets: vec![],
    };

    let validated = validate_pack(&pack, None, None).unwrap();
    let mut sys = AbilitySystem::with_builtins(validated);
    let mut rng = AbilityRng::from_seed(3);

    sys.spawn_actor(
        1,
        &["S".into()],
        &[],
        &[
            ("ab.concurrent_wait_tag".into(), 1),
            ("ab.cost_and_cancel".into(), 1),
        ],
    );

    // Spawn 2 concurrent InstancedPerExecution instances -> State.Armed tag refcount becomes 2!
    let o1 = sys.activate_ability(
        1,
        "ab.concurrent_wait_tag",
        TargetingData::SelfOnly,
        &mut rng,
    );
    let o2 = sys.activate_ability(
        1,
        "ab.concurrent_wait_tag",
        TargetingData::SelfOnly,
        &mut rng,
    );
    assert!(matches!(o1, ActivationOutcome::Activated(Some(_))));
    assert!(matches!(o2, ActivationOutcome::Activated(Some(_))));
    assert_ne!(o1, o2);
    assert_eq!(
        sys.actor(1).unwrap().tags.count_exact(&tag("State.Armed")),
        2
    );

    // Adding Trigger.Detonate wakes BOTH WaitForTag tasks -> Charges increases by 2, State.Armed drops to 0!
    sys.add_loose_tag(1, tag("Trigger.Detonate"), 1, &mut rng);
    assert_eq!(sys.attribute_current(1, "Charges"), Some(2.0));
    assert_eq!(
        sys.actor(1).unwrap().tags.count_exact(&tag("State.Armed")),
        0
    );
    assert!(sys.actor(1).unwrap().active_abilities.is_empty());

    // Arm one trap again, then activate ab.cost_and_cancel -> cancels Ability.Trap and spends 1 Charge
    sys.remove_loose_tag(1, &tag("Trigger.Detonate"), 1, &mut rng);
    sys.activate_ability(
        1,
        "ab.concurrent_wait_tag",
        TargetingData::SelfOnly,
        &mut rng,
    );
    assert_eq!(sys.actor(1).unwrap().active_abilities.len(), 1);
    sys.activate_ability(1, "ab.cost_and_cancel", TargetingData::SelfOnly, &mut rng);
    assert!(sys.actor(1).unwrap().active_abilities.is_empty());
    assert_eq!(sys.attribute_current(1, "Charges"), Some(1.0));
}

#[test]
fn targeting_modes_active_blocking_event_timeout_and_set_by_caller() {
    let pack = AbilityPack {
        schema_version: ABILITY_PACK_SCHEMA_VERSION,
        pack_id: "edge_cases".into(),
        ticks_per_second: 60,
        strict_tags: false,
        tags: vec![],
        curves: vec![CurveDef {
            id: "step_curve".into(),
            interp: CurveInterp::Step,
            keys: vec![
                CurveKeyframe { x: 1.0, y: 1.0 },
                CurveKeyframe { x: 3.0, y: 2.0 },
            ],
        }],
        attribute_sets: vec![AttributeSetDef {
            id: "S".into(),
            attributes: vec![
                AttributeDef {
                    id: "Hp".into(),
                    base_value: 100.0,
                    min_value: Some(0.0),
                    max_value: Some(100.0),
                    min_attribute: None,
                    max_attribute: None,
                    clamp_base: true,
                    derived: None,
                },
                AttributeDef {
                    id: "Speed".into(),
                    base_value: 10.0,
                    min_value: Some(0.0),
                    max_value: None,
                    min_attribute: None,
                    max_attribute: None,
                    clamp_base: true,
                    derived: None,
                },
                AttributeDef {
                    id: "ClampedSpeed".into(),
                    base_value: 0.0,
                    min_value: None,
                    max_value: None,
                    min_attribute: None,
                    max_attribute: None,
                    clamp_base: false,
                    derived: Some(DerivedFormula::Clamp {
                        source: "Speed".into(),
                        min: 2.0,
                        max: 8.0,
                    }),
                },
            ],
        }],
        effects: vec![
            EffectDef {
                id: "eff.aoe_hit".into(),
                duration: EffectDurationPolicy::Instant,
                periodic: None,
                stacking: None,
                modifiers: vec![EffectModifierDef {
                    attribute: "Hp".into(),
                    op: ModifierOp::Add,
                    channel: 0,
                    priority: 0,
                    magnitude: MagnitudeSpec::SetByCaller {
                        key: "aoe_dmg".into(),
                        default: -5.0,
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
            },
            EffectDef {
                id: "eff.slow_divide".into(),
                duration: EffectDurationPolicy::Infinite,
                periodic: None,
                stacking: None,
                modifiers: vec![EffectModifierDef {
                    attribute: "Speed".into(),
                    op: ModifierOp::Divide,
                    channel: 0,
                    priority: 0,
                    magnitude: MagnitudeSpec::ScalableFloat {
                        value: 2.0,
                        curve: Some("step_curve".into()),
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
            },
        ],
        abilities: vec![
            AbilityDef {
                id: "ab.channel_block".into(),
                instancing: InstancingPolicy::InstancedPerActor,
                input_binding: None,
                cost_effect: None,
                attribute_costs: vec![],
                cooldown: None,
                ability_tags: tags(&["Ability.Channel"]),
                cancel_abilities_with_tag: GameplayTagContainer::new(),
                block_abilities_with_tag: tags(&["Ability.AoE"]),
                activation_owned_tags: GameplayTagContainer::new(),
                activation_required_tags: GameplayTagContainer::new(),
                activation_blocked_tags: GameplayTagContainer::new(),
                source_required_tags: GameplayTagContainer::new(),
                source_blocked_tags: GameplayTagContainer::new(),
                target_required_tags: GameplayTagContainer::new(),
                target_blocked_tags: GameplayTagContainer::new(),
                cancel_on_tags: GameplayTagContainer::new(),
                queue_window_ticks: 0,
                steps: vec![AbilityStepDef::WaitForEvent {
                    event_tag: tag("Montage.Finish"),
                    timeout_ticks: Some(4),
                    cancel_on_timeout: true,
                }],
            },
            AbilityDef {
                id: "ab.aoe_blast".into(),
                instancing: InstancingPolicy::NonInstanced,
                input_binding: None,
                cost_effect: None,
                attribute_costs: vec![],
                cooldown: None,
                ability_tags: tags(&["Ability.AoE"]),
                cancel_abilities_with_tag: GameplayTagContainer::new(),
                block_abilities_with_tag: GameplayTagContainer::new(),
                activation_owned_tags: GameplayTagContainer::new(),
                activation_required_tags: GameplayTagContainer::new(),
                activation_blocked_tags: GameplayTagContainer::new(),
                source_required_tags: GameplayTagContainer::new(),
                source_blocked_tags: GameplayTagContainer::new(),
                target_required_tags: tags(&["Target.Enemy"]),
                target_blocked_tags: tags(&["Target.Invulnerable"]),
                cancel_on_tags: GameplayTagContainer::new(),
                queue_window_ticks: 0,
                steps: vec![AbilityStepDef::ApplyEffects {
                    target: EffectTarget::AllTargets,
                    effects: vec!["eff.aoe_hit".into()],
                    set_by_caller: BTreeMap::from([("aoe_dmg".into(), -18.0)]),
                }],
            },
        ],
        ability_sets: vec![],
    };

    let validated = validate_pack(&pack, None, None).unwrap();
    let mut sys = AbilitySystem::with_builtins(validated);
    let mut rng = AbilityRng::from_seed(55);

    sys.spawn_actor(
        1,
        &["S".into()],
        &[],
        &[("ab.channel_block".into(), 1), ("ab.aoe_blast".into(), 1)],
    );
    sys.spawn_actor(2, &["S".into()], &[tag("Target.Enemy")], &[]);
    sys.spawn_actor(3, &["S".into()], &[tag("Target.Enemy")], &[]);

    // Derived Clamp: Speed=10 clamps to 8. Apply Divide(2.0 * step_curve(level=2)=1.0) -> Speed=5, ClampedSpeed=5.
    assert_eq!(sys.attribute_current(1, "ClampedSpeed"), Some(8.0));
    sys.apply_effect(1, 1, "eff.slow_divide", 2, BTreeMap::new(), &mut rng);
    assert_eq!(sys.attribute_current(1, "Speed"), Some(5.0));
    assert_eq!(sys.attribute_current(1, "ClampedSpeed"), Some(5.0));

    // Active ability with `block_abilities_with_tag: Ability.AoE` blocks ab.aoe_blast!
    sys.activate_ability(1, "ab.channel_block", TargetingData::SelfOnly, &mut rng);
    let blocked = sys.activate_ability(
        1,
        "ab.aoe_blast",
        TargetingData::Location {
            position: [1.0, 0.0, 2.0],
            radius: 5.0,
            affected_actors: vec![2, 3],
        },
        &mut rng,
    );
    assert_eq!(
        blocked,
        ActivationOutcome::Failed(ActivationFailureReason::BlockedByActiveAbility)
    );

    // Wait 4 ticks -> WaitForEvent times out with cancel_on_timeout=true!
    let mut saw_timeout_cancel = false;
    for _ in 0..4 {
        for ev in sys.step(&[], &mut rng) {
            if matches!(
                ev,
                AbilityEvent::AbilityCancelled {
                    reason: CancelReason::TaskTimeout,
                    ..
                }
            ) {
                saw_timeout_cancel = true;
            }
        }
    }
    assert!(saw_timeout_cancel);

    // Now AoE blast hits both targets in Location targeting with SetByCaller(-18.0)!
    let ok = sys.activate_ability(
        1,
        "ab.aoe_blast",
        TargetingData::Location {
            position: [1.0, 0.0, 2.0],
            radius: 5.0,
            affected_actors: vec![2, 3],
        },
        &mut rng,
    );
    assert_eq!(ok, ActivationOutcome::Activated(None));
    assert_eq!(sys.attribute_current(2, "Hp"), Some(82.0));
    assert_eq!(sys.attribute_current(3, "Hp"), Some(82.0));

    // Target blocked tag rejects AoE blast
    sys.add_loose_tag(2, tag("Target.Invulnerable"), 1, &mut rng);
    let rejected = sys.activate_ability(
        1,
        "ab.aoe_blast",
        TargetingData::SingleTarget { target: 2 },
        &mut rng,
    );
    assert_eq!(
        rejected,
        ActivationOutcome::Failed(ActivationFailureReason::TargetRequirementsNotMet)
    );
}
