//! Tests for NPC perception: sight cone/peripheral/range/LOS raycasting, hearing falloff,
//! damage & touch senses, team affiliation, last-known position memory, awareness ladder, and aging.

use aether_npc::{
    AabbObstacle, AabbRaycastWorld, AwarenessLevel, Blackboard, ClearRaycast, DamageEvent,
    EntityId, HearingEvent, PerceptionConfig, PerceptionInput, PerceptionSystem, SenseKind,
    SightTarget, SoundFalloff, TeamAttitude, TeamId, TeamMatrix, TouchEvent, Vec3,
};

const GUARD: EntityId = EntityId(1);
const PLAYER: EntityId = EntityId(2);
const ALLY: EntityId = EntityId(3);
const CIVILIAN: EntityId = EntityId(4);

const TEAM_GUARD: TeamId = TeamId(1);
const TEAM_PLAYER: TeamId = TeamId(2);
const TEAM_NEUTRAL: TeamId = TeamId(3);

fn default_teams() -> TeamMatrix {
    let mut m = TeamMatrix::new(TeamAttitude::Hostile);
    m.set_symmetric(TEAM_GUARD, TEAM_NEUTRAL, TeamAttitude::Neutral);
    m
}

#[test]
fn sight_cone_peripheral_range_hysteresis_and_los_occlusion() {
    let mut cfg = PerceptionConfig::default();
    cfg.sight.range = 15.0;
    cfg.sight.lose_sight_range = 19.0;
    cfg.sight.fov_deg = 80.0;
    cfg.sight.peripheral_fov_deg = 140.0;
    cfg.sight.peripheral_gain_scale = 0.25;
    cfg.sight.gain_rate = 1.0;

    let teams = default_teams();
    let mut world = AabbRaycastWorld::new();
    // Place an opaque wall between z=4 and z=6 across x in [-2, 2]
    world.add_box(AabbObstacle::new(
        Vec3::new(-2.0, 0.0, 4.0),
        Vec3::new(2.0, 3.0, 6.0),
    ));

    let mut perc = PerceptionSystem::new(cfg);

    // 1. Target behind observer -> not seen
    perc.update(
        &PerceptionInput {
            observer_id: GUARD,
            observer_team: TEAM_GUARD,
            observer_pos: Vec3::new(0.0, 1.5, 0.0),
            observer_forward: Vec3::Z,
            sight_targets: &[SightTarget {
                entity: PLAYER,
                team: TEAM_PLAYER,
                position: Vec3::new(0.0, 1.5, -5.0),
                visibility: 1.0,
            }],
            hearing_events: &[],
            damage_events: &[],
            touch_events: &[],
        },
        &teams,
        &world,
        0.5,
    );
    assert!(perc.memory(PLAYER).is_none());

    // 2. Target in front, but occluded by AABB wall -> not seen
    perc.update(
        &PerceptionInput {
            observer_id: GUARD,
            observer_team: TEAM_GUARD,
            observer_pos: Vec3::new(0.0, 1.5, 0.0),
            observer_forward: Vec3::Z,
            sight_targets: &[SightTarget {
                entity: PLAYER,
                team: TEAM_PLAYER,
                position: Vec3::new(0.0, 1.5, 10.0),
                visibility: 1.0,
            }],
            hearing_events: &[],
            damage_events: &[],
            touch_events: &[],
        },
        &teams,
        &world,
        0.5,
    );
    assert!(perc.memory(PLAYER).is_none());

    // 3. Target steps into peripheral cone (~55 deg off axis, clear of wall) -> slower awareness gain
    let periph_pos = Vec3::new(8.2, 1.5, 5.7); // ~55 deg, dist ~10m
    perc.update(
        &PerceptionInput {
            observer_id: GUARD,
            observer_team: TEAM_GUARD,
            observer_pos: Vec3::new(0.0, 1.5, 0.0),
            observer_forward: Vec3::Z,
            sight_targets: &[SightTarget {
                entity: PLAYER,
                team: TEAM_PLAYER,
                position: periph_pos,
                visibility: 1.0,
            }],
            hearing_events: &[],
            damage_events: &[],
            touch_events: &[],
        },
        &teams,
        &world,
        0.5,
    );
    let periph_aw = perc
        .memory(PLAYER)
        .expect("seen in peripheral cone")
        .awareness;
    assert!(periph_aw > 0.0 && periph_aw < 0.25);

    // 4. Target steps into central cone (clear of wall: x=2.4 > 2.0 at z=4, angle ~31 deg < 40 deg) -> rapid gain
    let clear_pos = Vec3::new(6.0, 1.5, 10.0);
    perc.update(
        &PerceptionInput {
            observer_id: GUARD,
            observer_team: TEAM_GUARD,
            observer_pos: Vec3::new(0.0, 1.5, 0.0),
            observer_forward: Vec3::Z,
            sight_targets: &[SightTarget {
                entity: PLAYER,
                team: TEAM_PLAYER,
                position: clear_pos,
                visibility: 1.0,
            }],
            hearing_events: &[],
            damage_events: &[],
            touch_events: &[],
        },
        &teams,
        &world,
        0.5,
    );
    let central_delta = perc.memory(PLAYER).unwrap().awareness - periph_aw;
    assert!(central_delta > periph_aw);

    // 5. Target backs up to ~16.9m (past range=15, inside lose_sight_range=19, clear of wall) -> remains visible via hysteresis!
    let far_pos = Vec3::new(9.5, 1.5, 14.0); // dist ~16.92m, angle ~34 deg, x=2.71 at z=4
    perc.update(
        &PerceptionInput {
            observer_id: GUARD,
            observer_team: TEAM_GUARD,
            observer_pos: Vec3::new(0.0, 1.5, 0.0),
            observer_forward: Vec3::Z,
            sight_targets: &[SightTarget {
                entity: PLAYER,
                team: TEAM_PLAYER,
                position: far_pos,
                visibility: 1.0,
            }],
            hearing_events: &[],
            damage_events: &[],
            touch_events: &[],
        },
        &teams,
        &world,
        0.5,
    );
    assert!(perc.memory(PLAYER).unwrap().currently_visible);
    assert!(perc.dump_text().contains("entity#2"));
}

#[test]
fn hearing_linear_and_inverse_square_falloff_and_team_filtering() {
    let mut cfg = PerceptionConfig::default();
    cfg.hearing.range = 10.0;
    cfg.hearing.min_audibility = 0.1;
    cfg.hearing.awareness_scale = 0.8;
    cfg.hearing.falloff = SoundFalloff::Linear;

    let teams = default_teams();
    let mut perc = PerceptionSystem::new(cfg.clone());

    // Friendly and neutral noises ignored by default enemies_only filter
    perc.update(
        &PerceptionInput {
            observer_id: GUARD,
            observer_team: TEAM_GUARD,
            observer_pos: Vec3::ZERO,
            observer_forward: Vec3::Z,
            sight_targets: &[],
            hearing_events: &[
                HearingEvent {
                    source: ALLY,
                    team: TEAM_GUARD,
                    position: Vec3::new(1.0, 0.0, 0.0),
                    loudness: 1.0,
                    max_range: None,
                    tag: Some("ally_step".into()),
                },
                HearingEvent {
                    source: CIVILIAN,
                    team: TEAM_NEUTRAL,
                    position: Vec3::new(1.0, 0.0, 0.0),
                    loudness: 1.0,
                    max_range: None,
                    tag: Some("civ_step".into()),
                },
                // Hostile footstep too far (> 10m)
                HearingEvent {
                    source: PLAYER,
                    team: TEAM_PLAYER,
                    position: Vec3::new(0.0, 0.0, 12.0),
                    loudness: 1.0,
                    max_range: None,
                    tag: Some("far_step".into()),
                },
            ],
            damage_events: &[],
            touch_events: &[],
        },
        &teams,
        &ClearRaycast,
        0.1,
    );
    assert!(perc.memories().is_empty());

    // Hostile footstep at 5m -> linear audibility = 0.5 -> awareness = 0.4 -> Suspicious
    perc.update(
        &PerceptionInput {
            observer_id: GUARD,
            observer_team: TEAM_GUARD,
            observer_pos: Vec3::ZERO,
            observer_forward: Vec3::Z,
            sight_targets: &[],
            hearing_events: &[HearingEvent {
                source: PLAYER,
                team: TEAM_PLAYER,
                position: Vec3::new(0.0, 0.0, -5.0),
                loudness: 1.0,
                max_range: None,
                tag: Some("footstep".into()),
            }],
            damage_events: &[],
            touch_events: &[],
        },
        &teams,
        &ClearRaycast,
        0.1,
    );
    let mem = perc.memory(PLAYER).expect("heard player");
    assert_eq!(mem.level, AwarenessLevel::Suspicious);
    assert!((mem.awareness - 0.4).abs() < 1e-5);
    assert_eq!(mem.last_known_position, Vec3::new(0.0, 0.0, -5.0));

    // Inverse-square falloff check
    cfg.hearing.falloff = SoundFalloff::InverseSquare {
        reference_distance: 4.0,
    };
    let mut inv_perc = PerceptionSystem::new(cfg);
    inv_perc.update(
        &PerceptionInput {
            observer_id: GUARD,
            observer_team: TEAM_GUARD,
            observer_pos: Vec3::ZERO,
            observer_forward: Vec3::Z,
            sight_targets: &[],
            hearing_events: &[HearingEvent {
                source: PLAYER,
                team: TEAM_PLAYER,
                position: Vec3::new(4.0, 0.0, 0.0), // dist == ref_dist -> 0.5 * loudness
                loudness: 1.0,
                max_range: None,
                tag: None,
            }],
            damage_events: &[],
            touch_events: &[],
        },
        &teams,
        &ClearRaycast,
        0.1,
    );
    let inv_mem = inv_perc.memory(PLAYER).unwrap();
    assert!((inv_mem.awareness - 0.4).abs() < 1e-5);
}

#[test]
fn damage_and_touch_senses_and_stimulus_aging_forgetting() {
    let mut cfg = PerceptionConfig::default();
    cfg.damage.max_age_secs = 2.0;
    cfg.touch.max_age_secs = 1.0;
    cfg.awareness.decay_delay_secs = 0.5;
    cfg.awareness.decay_rate_per_sec = 0.5;
    cfg.awareness.forget_after_secs = 5.0;

    let teams = default_teams();
    let mut perc = PerceptionSystem::new(cfg);

    // Touch bump raises awareness to Alerted (0.85 default)
    perc.update(
        &PerceptionInput {
            observer_id: GUARD,
            observer_team: TEAM_GUARD,
            observer_pos: Vec3::ZERO,
            observer_forward: Vec3::Z,
            sight_targets: &[],
            hearing_events: &[],
            damage_events: &[],
            touch_events: &[TouchEvent {
                other: PLAYER,
                team: TEAM_PLAYER,
                position: Vec3::new(0.0, 0.0, -0.5),
                intensity: 1.0,
            }],
        },
        &teams,
        &ClearRaycast,
        0.1,
    );
    assert_eq!(perc.memory(PLAYER).unwrap().level, AwarenessLevel::Alerted);
    assert!(perc.memory(PLAYER).unwrap().stimuli[&SenseKind::Touch].active);

    // Damage from behind updates LKP and hits awareness=1.0
    perc.update(
        &PerceptionInput {
            observer_id: GUARD,
            observer_team: TEAM_GUARD,
            observer_pos: Vec3::ZERO,
            observer_forward: Vec3::Z,
            sight_targets: &[],
            hearing_events: &[],
            damage_events: &[DamageEvent {
                instigator: PLAYER,
                team: TEAM_PLAYER,
                source_position: Vec3::new(-3.0, 0.0, -4.0),
                hit_position: Vec3::ZERO,
                amount: 25.0,
            }],
            touch_events: &[],
        },
        &teams,
        &ClearRaycast,
        0.1,
    );
    assert_eq!(
        perc.memory(PLAYER).unwrap().last_known_position,
        Vec3::new(-3.0, 0.0, -4.0)
    );

    let mut bb = Blackboard::new();
    perc.sync_to_blackboard(Vec3::ZERO, &mut bb).unwrap();
    assert_eq!(bb.get_str("perception.awareness_level"), Some("alerted"));
    assert_eq!(bb.get_bool("perception.took_damage"), Some(true));
    assert_eq!(bb.get_entity("perception.target_entity"), Some(PLAYER));

    // Advance without stimuli: hysteresis drops Alerted -> Suspicious -> Unaware -> forgotten
    for _ in 0..35 {
        perc.update(
            &PerceptionInput {
                observer_id: GUARD,
                observer_team: TEAM_GUARD,
                observer_pos: Vec3::ZERO,
                observer_forward: Vec3::Z,
                sight_targets: &[],
                hearing_events: &[],
                damage_events: &[],
                touch_events: &[],
            },
            &teams,
            &ClearRaycast,
            0.1,
        );
    }
    assert!(perc.memory(PLAYER).is_none());
    perc.sync_to_blackboard(Vec3::ZERO, &mut bb).unwrap();
    assert_eq!(bb.get_str("perception.awareness_level"), Some("unaware"));
    assert_eq!(bb.get_entity("perception.target_entity"), None);
}
