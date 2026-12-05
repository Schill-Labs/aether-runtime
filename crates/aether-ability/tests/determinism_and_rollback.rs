//! Replay determinism, rollback snapshot/restore, and fixed-seed property-style tests.

use aether_ability::{
    load_pack_from_str, AbilityCommand, AbilityEvent, AbilityRng, AbilitySnapshot, AbilitySystem,
    ExecutionRegistry, GameplayTag, GameplayTagContainer, SnapshotError, TargetingData,
};
use std::collections::BTreeMap;

fn tag(s: &str) -> GameplayTag {
    GameplayTag::parse(s).unwrap()
}

fn new_sample_system() -> AbilitySystem {
    let json = include_str!("../data/fantasy_combat.json");
    let reg = ExecutionRegistry::with_builtins();
    let pack = load_pack_from_str(json, Some("data/fantasy_combat.json"), Some(&reg)).unwrap();
    AbilitySystem::new(pack, reg)
}

/// Generate a deterministic multi-actor command script of `ticks` steps from `seed`.
fn generate_command_script(seed: u64, ticks: usize) -> Vec<Vec<AbilityCommand>> {
    let mut gen_rng = AbilityRng::from_seed(seed ^ 0x517C_C1B7_2722_0A95);
    let mut script = Vec::with_capacity(ticks);

    let actors = [1u64, 2, 3, 4];
    let inputs = [
        "Input.Skill1",
        "Input.Skill2",
        "Input.Skill3",
        "Input.Skill4",
        "Input.Primary",
    ];
    let release_tag = tag("Montage.Fireball.Release");
    let debuff_tag = GameplayTagContainer::from_strs(&["Effect.Debuff"]).unwrap();

    // Tick 1: spawn 4 combatants
    let mut tick0 = Vec::new();
    for &id in &actors {
        tick0.push(AbilityCommand::SpawnActor {
            actor: id,
            attribute_sets: vec!["CombatSet".into()],
            initial_tags: vec![tag("State.Alive")],
            granted_abilities: vec![
                ("ability.fireball".into(), ((id % 3) + 1) as u32),
                ("ability.rejuvenation".into(), 1),
                ("ability.arcane_shield".into(), 1),
                ("ability.stun_slam".into(), 1),
                ("ability.venom_strike".into(), 1),
                ("ability.cleanse".into(), 1),
            ],
        });
    }
    script.push(tick0);

    for t in 1..ticks {
        let mut cmds = Vec::new();
        // Periodically top up mana so fights stay active across hundreds of ticks.
        if t % 25 == 0 {
            for &id in &actors {
                cmds.push(AbilityCommand::SetAttributeBase {
                    actor: id,
                    attribute: "Combat.Mana".into(),
                    value: 100.0,
                });
            }
        }
        // Each tick issue 1..=3 randomized commands.
        let count = gen_rng.range_u64_inclusive(1, 3);
        for _ in 0..count {
            let actor = actors[(gen_rng.next_u64() % actors.len() as u64) as usize];
            let target = actors[(gen_rng.next_u64() % actors.len() as u64) as usize];
            match gen_rng.next_u64() % 7 {
                0 | 1 => {
                    let input = inputs[(gen_rng.next_u64() % inputs.len() as u64) as usize];
                    let targeting = if input == "Input.Skill3" {
                        TargetingData::SelfOnly
                    } else {
                        TargetingData::SingleTarget { target }
                    };
                    cmds.push(AbilityCommand::ActivateByInput {
                        actor,
                        input: input.into(),
                        targeting,
                    });
                }
                2 => {
                    cmds.push(AbilityCommand::SendGameplayEvent {
                        actor,
                        event_tag: release_tag.clone(),
                    });
                }
                3 => {
                    cmds.push(AbilityCommand::ActivateAbility {
                        actor,
                        ability: "ability.cleanse".into(),
                        targeting: TargetingData::SelfOnly,
                    });
                }
                4 => {
                    cmds.push(AbilityCommand::ApplyEffect {
                        source: actor,
                        target,
                        effect: "effect.ignite_dot".into(),
                        level: 1,
                        set_by_caller: BTreeMap::new(),
                    });
                }
                5 => {
                    cmds.push(AbilityCommand::RemoveEffectsWithTags {
                        target,
                        tags: debuff_tag.clone(),
                    });
                }
                _ => {
                    let s = if gen_rng.chance(0.5) {
                        AbilityCommand::AddLooseTag {
                            actor,
                            tag: tag("Status.Silenced"),
                            count: 1,
                        }
                    } else {
                        AbilityCommand::RemoveLooseTag {
                            actor,
                            tag: tag("Status.Silenced"),
                            count: 1,
                        }
                    };
                    cmds.push(s);
                }
            }
        }
        script.push(cmds);
    }
    script
}

fn assert_system_invariants(sys: &AbilitySystem) {
    for actor_id in sys.actor_ids() {
        let state = sys.actor(actor_id).unwrap();
        for (attr_id, val) in state.attributes.iter() {
            assert!(
                val.base.is_finite() && val.current.is_finite(),
                "actor {actor_id} attribute {attr_id} became non-finite: {val:?}"
            );
            if let Some(def) = sys.pack().attributes.get(attr_id) {
                if let Some(min_v) = def.min_value {
                    assert!(
                        val.current + 1e-9 >= min_v,
                        "actor {actor_id} {attr_id} current {} < min {}",
                        val.current,
                        min_v
                    );
                }
                if let Some(max_v) = def.max_value {
                    assert!(
                        val.current <= max_v + 1e-9,
                        "actor {actor_id} {attr_id} current {} > max {}",
                        val.current,
                        max_v
                    );
                }
                if let Some(ref max_attr) = def.max_attribute {
                    if let Some(bound) = state.attributes.current(max_attr) {
                        assert!(
                            val.current <= bound + 1e-9,
                            "actor {actor_id} {attr_id} current {} > {max_attr} {}",
                            val.current,
                            bound
                        );
                    }
                }
            }
        }
        for (t, count) in state.tags.iter() {
            assert!(count > 0, "actor {actor_id} stored zero-count tag {t}");
        }
        for eff in state.active_effects.values() {
            assert!(
                eff.stacks >= 1,
                "active effect {} has 0 stacks",
                eff.effect_id
            );
        }
    }
}

#[test]
fn replay_determinism_bit_exact_across_300_ticks() {
    let script = generate_command_script(0xDEAD_BEEF_CAFE_0001, 300);

    let mut sys_a = new_sample_system();
    let mut sys_b = new_sample_system();
    let mut rng_a = AbilityRng::from_seed(7777);
    let mut rng_b = AbilityRng::from_seed(7777);

    for (idx, cmds) in script.iter().enumerate() {
        let ev_a: Vec<AbilityEvent> = sys_a.step(cmds, &mut rng_a);
        let ev_b: Vec<AbilityEvent> = sys_b.step(cmds, &mut rng_b);
        assert_eq!(ev_a, ev_b, "events diverged at tick {}", idx + 1);
        assert_eq!(
            sys_a.state_hash_with_rng(&rng_a),
            sys_b.state_hash_with_rng(&rng_b),
            "state hash diverged at tick {}",
            idx + 1
        );
    }

    // Sanity check: state hash is non-trivial and matches hex encoding length (64 hex chars).
    assert_eq!(sys_a.state_hash_hex().len(), 64);
}

#[test]
fn rollback_snapshot_restore_matches_uninterrupted_simulation() {
    let script = generate_command_script(0x1234_5678_9ABC_DEF0, 220);
    let rollback_tick = 100usize;

    // 1. Uninterrupted reference run
    let mut reference = new_sample_system();
    let mut ref_rng = AbilityRng::from_seed(4242);
    for cmds in &script {
        reference.step(cmds, &mut ref_rng);
    }
    let expected_hash = reference.state_hash_with_rng(&ref_rng);

    // 2. Rollback client run: advance to tick 100, snapshot + serialize JSON, mispredict to tick 160,
    //    restore from JSON snapshot, and re-simulate authoritative ticks 101..=220!
    let mut client = new_sample_system();
    let mut client_rng = AbilityRng::from_seed(4242);
    for cmds in &script[..rollback_tick] {
        client.step(cmds, &mut client_rng);
    }
    let snap = client.snapshot();
    let snap_rng = client_rng;
    let snap_json = serde_json::to_string(&snap).expect("snapshot serializes");
    let round_trip_snap: AbilitySnapshot =
        serde_json::from_str(&snap_json).expect("snapshot deserializes");
    assert_eq!(snap, round_trip_snap);

    // Mispredict with wrong inputs (despawn actor 1 and spam abilities)
    let mispredict_script = generate_command_script(0x9999_8888, 60);
    for cmds in &mispredict_script[1..] {
        client.step(cmds, &mut client_rng);
    }
    assert_ne!(client.state_hash_with_rng(&client_rng), expected_hash);

    // Rollback & replay authoritative command log
    client
        .restore(&round_trip_snap)
        .expect("snapshot restores cleanly");
    client_rng = snap_rng;
    for cmds in &script[rollback_tick..] {
        client.step(cmds, &mut client_rng);
    }

    assert_eq!(
        client.state_hash_with_rng(&client_rng),
        expected_hash,
        "post-rollback replay must match uninterrupted reference hash bit-for-bit"
    );
}

#[test]
fn snapshot_restore_rejects_corrupted_or_mismatched_state() {
    let mut sys = new_sample_system();
    let mut rng = AbilityRng::from_seed(10);
    sys.spawn_actor_from_set(1, "Archetype.FireMage");
    let valid = sys.snapshot();
    let hash_before = sys.state_hash();

    // 1. Unsupported version
    let mut bad_ver = valid.clone();
    bad_ver.version = 999;
    assert_eq!(
        sys.restore(&bad_ver),
        Err(SnapshotError::UnsupportedVersion {
            found: 999,
            expected: 1
        })
    );

    // 2. Mismatched pack hash
    let mut bad_pack = valid.clone();
    bad_pack.pack_hash[0] ^= 0xFF;
    assert_eq!(sys.restore(&bad_pack), Err(SnapshotError::PackHashMismatch));

    // 3. Non-finite attribute value
    let mut bad_nan = valid.clone();
    bad_nan.actors.get_mut(&1).unwrap().attributes.insert(
        "Combat.Health".into(),
        aether_ability::AttributeValue::new(f64::NAN),
    );
    assert!(matches!(
        sys.restore(&bad_nan),
        Err(SnapshotError::InvalidState(_))
    ));

    // 4. Unknown granted ability
    let mut bad_ab = valid.clone();
    bad_ab.actors.get_mut(&1).unwrap().granted_abilities.insert(
        "ability.nonexistent".into(),
        aether_ability::GrantedAbility {
            ability_id: "ability.nonexistent".into(),
            level: 1,
        },
    );
    assert!(matches!(
        sys.restore(&bad_ab),
        Err(SnapshotError::InvalidState(_))
    ));

    // 5. Failed restores never mutate live state!
    assert_eq!(sys.state_hash(), hash_before);
    let _ = rng.next_u64();
}

#[test]
fn property_style_fixed_seed_stress_invariants_and_rollback() {
    let seeds = [
        0x0000_0001_u64,
        0x0000_002A_u64,
        0x1337_C0DE_u64,
        0xFACE_B00C_u64,
        0x8BAD_F00D_u64,
        0xAEE7_AB1E_u64,
    ];

    for seed in seeds {
        let script = generate_command_script(seed, 200);
        let mut sys = new_sample_system();
        let mut rng = AbilityRng::from_seed(seed);

        let mut checkpoint_snap = None;
        let mut checkpoint_rng = None;
        let checkpoint_tick = 80;

        for (i, cmds) in script.iter().enumerate() {
            if i == checkpoint_tick {
                checkpoint_snap = Some(sys.snapshot());
                checkpoint_rng = Some(rng);
            }
            sys.step(cmds, &mut rng);
            assert_system_invariants(&sys);
        }
        let final_hash = sys.state_hash_with_rng(&rng);

        // Rollback to tick 80 and replay -> exact match for every seed!
        let mut rollback_sys = new_sample_system();
        rollback_sys
            .restore(checkpoint_snap.as_ref().unwrap())
            .unwrap();
        let mut rollback_rng = checkpoint_rng.unwrap();
        for cmds in &script[checkpoint_tick..] {
            rollback_sys.step(cmds, &mut rollback_rng);
            assert_system_invariants(&rollback_sys);
        }
        assert_eq!(
            rollback_sys.state_hash_with_rng(&rollback_rng),
            final_hash,
            "seed {seed:#x} failed rollback hash equivalence"
        );
    }
}
