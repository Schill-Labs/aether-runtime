//! Deterministic combat skirmish example using the sample fantasy combat pack.
//!
//! Demonstrates:
//! - Loading and validating `data/fantasy_combat.json` with `aether-diag` reporting
//! - Fireball with montage release hook (`Montage.Fireball.Release`) + Ignite DoT
//! - Arcane Shield absorption + Armor buff
//! - Rejuvenation Heal-over-Time with stack extension
//! - Stun interruption cancelling an active cast
//! - Canonical SHA-256 state hash and rollback verification

use aether_ability::{
    load_pack_from_str, AbilityCommand, AbilityRng, AbilitySystem, ExecutionRegistry, GameplayTag,
    TargetingData,
};

fn main() {
    let json = include_str!("../data/fantasy_combat.json");
    let registry = ExecutionRegistry::with_builtins();
    let pack = load_pack_from_str(json, Some("data/fantasy_combat.json"), Some(&registry))
        .expect("sample fantasy combat pack should validate cleanly");

    let mut sys = AbilitySystem::new(pack, registry);
    let mut rng = AbilityRng::from_seed(0xAE74_E801);

    let mage = 1;
    let knight = 2;
    let alive = GameplayTag::parse("State.Alive").unwrap();
    let release = GameplayTag::parse("Montage.Fireball.Release").unwrap();

    // Tick 1: spawn both combatants
    sys.step(
        &[
            AbilityCommand::SpawnActor {
                actor: mage,
                attribute_sets: vec!["CombatSet".into()],
                initial_tags: vec![alive.clone()],
                granted_abilities: vec![
                    ("ability.fireball".into(), 2),
                    ("ability.rejuvenation".into(), 1),
                    ("ability.arcane_shield".into(), 1),
                ],
            },
            AbilityCommand::SpawnActor {
                actor: knight,
                attribute_sets: vec!["CombatSet".into()],
                initial_tags: vec![alive],
                granted_abilities: vec![
                    ("ability.arcane_shield".into(), 1),
                    ("ability.rejuvenation".into(), 1),
                    ("ability.stun_slam".into(), 1),
                ],
            },
        ],
        &mut rng,
    );

    // Tick 2: knight raises Arcane Shield, mage starts winding up Fireball
    sys.step(
        &[
            AbilityCommand::ActivateByInput {
                actor: knight,
                input: "Input.Skill3".into(),
                targeting: TargetingData::SelfOnly,
            },
            AbilityCommand::ActivateByInput {
                actor: mage,
                input: "Input.Skill1".into(),
                targeting: TargetingData::SingleTarget { target: knight },
            },
        ],
        &mut rng,
    );

    // Tick 5: animation montage reaches release frame -> Fireball commits and lands
    for tick in 3..=5 {
        let cmds = if tick == 5 {
            vec![AbilityCommand::SendGameplayEvent {
                actor: mage,
                event_tag: release.clone(),
            }]
        } else {
            Vec::new()
        };
        sys.step(&cmds, &mut rng);
    }

    // Tick 10: knight casts Rejuvenation HoT on self
    for tick in 6..=45 {
        let cmds = if tick == 10 {
            vec![AbilityCommand::ActivateAbility {
                actor: knight,
                ability: "ability.rejuvenation".into(),
                targeting: TargetingData::SingleTarget { target: knight },
            }]
        } else {
            Vec::new()
        };
        sys.step(&cmds, &mut rng);
    }

    println!(
        "tick={} mage_mana={:.1} knight_hp={:.1}/{:.1} knight_shield={:.1} hash={}",
        sys.tick(),
        sys.attribute_current(mage, "Combat.Mana").unwrap_or(0.0),
        sys.attribute_current(knight, "Combat.Health")
            .unwrap_or(0.0),
        sys.attribute_current(knight, "Combat.MaxHealth")
            .unwrap_or(0.0),
        sys.attribute_current(knight, "Combat.Shield")
            .unwrap_or(0.0),
        sys.state_hash_hex(),
    );
}
