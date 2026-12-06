//! Comprehensive deterministic integration tests for `aether-soundbank`.

use aether_soundbank::*;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn make_sound(id: &str, path: &str, bus: &str) -> SoundAssetDef {
    SoundAssetDef {
        id: id.to_string(),
        asset_path: path.to_string(),
        bus: bus.to_string(),
        sample_rate_hz: DEFAULT_SAMPLE_RATE_HZ,
        total_frames: Some(48_000),
        channels: 1,
        volume_db: 0.0,
        volume_random_db: RangeF32::zero(),
        pitch_semitones: 0.0,
        pitch_random_semitones: RangeF32::zero(),
        loop_points: None,
        streaming: StreamingMode::Memory,
        attenuation_profile: None,
        spatial: None,
        voice_rules: VoiceRules::default(),
        loudness_lufs: None,
        true_peak_dbtp: None,
    }
}

fn load_sample_bank() -> SoundBankManifest {
    let path = repo_root().join("docs/audio/samples/combat_soundbank.json");
    let raw = std::fs::read_to_string(&path).expect("read sample combat_soundbank.json");
    parse_bank_json("combat_soundbank.json", &raw).expect("parse sample soundbank")
}

fn load_sample_music() -> AdaptiveMusicSystem {
    let path = repo_root().join("docs/audio/samples/adaptive_music_combat_explore_stealth.json");
    let raw = std::fs::read_to_string(&path).expect("read sample adaptive music json");
    parse_music_json("adaptive_music_combat_explore_stealth.json", &raw)
        .expect("parse sample music")
}

// ============================================================================
// 1. Container Resolution with Seeded RNG
// ============================================================================

#[test]
fn random_container_seeded_rng_is_deterministic_weighted_and_avoids_repeats() {
    let mut bank = SoundBankManifest::new("bnk_rng", "RNG Test");
    for (id, path) in [
        ("s1", "audio/s1.wav"),
        ("s2", "audio/s2.wav"),
        ("s3", "audio/s3.wav"),
    ] {
        let mut s = make_sound(id, path, "sfx");
        s.volume_random_db = RangeF32::new(-2.0, 2.0);
        s.pitch_random_semitones = RangeF32::new(-1.5, 1.5);
        bank.sounds.push(s);
    }

    bank.containers.push(ContainerDef {
        id: "rand_avoid".to_string(),
        bus_override: None,
        volume_db: -1.0,
        volume_random_db: RangeF32::zero(),
        pitch_semitones: 0.5,
        pitch_random_semitones: RangeF32::zero(),
        voice_rules_override: None,
        kind: ContainerKind::Random {
            avoid_repeat_count: 2,
            children: vec![
                WeightedChild {
                    target: NodeRef::sound("s1"),
                    weight: 1.0,
                    volume_offset_db: 0.0,
                    pitch_offset_semitones: 0.0,
                },
                WeightedChild {
                    target: NodeRef::sound("s2"),
                    weight: 1.0,
                    volume_offset_db: 0.0,
                    pitch_offset_semitones: 0.0,
                },
                WeightedChild {
                    target: NodeRef::sound("s3"),
                    weight: 1.0,
                    volume_offset_db: 0.0,
                    pitch_offset_semitones: 0.0,
                },
            ],
        },
    });

    // Two resolvers with identical seeds produce bit-for-bit identical streams.
    let ctx = AudioContext::new();
    let mut r_a = ContainerResolver::new(0xA37E_5EED_0001);
    let mut r_b = ContainerResolver::new(0xA37E_5EED_0001);
    let mut r_diff = ContainerResolver::new(0xDEAD_BEEF_9999);

    let mut picks_a = Vec::new();
    let mut picks_diff = Vec::new();
    for _ in 0..120 {
        let res_a = r_a.resolve_node(&bank, &NodeRef::container("rand_avoid"), &ctx);
        let res_b = r_b.resolve_node(&bank, &NodeRef::container("rand_avoid"), &ctx);
        let res_d = r_diff.resolve_node(&bank, &NodeRef::container("rand_avoid"), &ctx);
        assert_eq!(
            res_a, res_b,
            "identical seeds must produce identical resolution"
        );
        assert_eq!(res_a.len(), 1);
        let s = &res_a[0];
        assert!(
            (-3.0..=1.0).contains(&s.volume_db),
            "volume_db {} outside [-3.0, 1.0]",
            s.volume_db
        );
        assert!(
            (-1.0..=2.0).contains(&s.pitch_semitones),
            "pitch_semitones {} outside [-1.0, 2.0]",
            s.pitch_semitones
        );
        picks_a.push(s.sound_id.clone());
        picks_diff.push(res_d[0].sound_id.clone());
    }
    assert_ne!(picks_a, picks_diff, "different seeds should diverge");

    // With 3 children and avoid_repeat_count=2, every consecutive window of 3 contains all 3 ids.
    for window in picks_a.windows(3) {
        let unique: HashSet<&str> = window.iter().map(String::as_str).collect();
        assert_eq!(
            unique.len(),
            3,
            "avoid_repeat_count=2 violated in window {window:?}"
        );
    }

    // Weighted bias check without avoid-repeat.
    bank.containers.push(ContainerDef {
        id: "rand_heavy".to_string(),
        bus_override: None,
        volume_db: 0.0,
        volume_random_db: RangeF32::zero(),
        pitch_semitones: 0.0,
        pitch_random_semitones: RangeF32::zero(),
        voice_rules_override: None,
        kind: ContainerKind::Random {
            avoid_repeat_count: 0,
            children: vec![
                WeightedChild {
                    target: NodeRef::sound("s1"),
                    weight: 9.0,
                    volume_offset_db: 0.0,
                    pitch_offset_semitones: 0.0,
                },
                WeightedChild {
                    target: NodeRef::sound("s2"),
                    weight: 1.0,
                    volume_offset_db: 0.0,
                    pitch_offset_semitones: 0.0,
                },
            ],
        },
    });
    let mut r_w = ContainerResolver::new(42);
    let mut s1_count = 0usize;
    for _ in 0..1000 {
        let p = r_w.resolve_node(&bank, &NodeRef::container("rand_heavy"), &ctx);
        if p[0].sound_id == "s1" {
            s1_count += 1;
        }
    }
    assert!(
        (850..=950).contains(&s1_count),
        "9:1 weight should pick s1 ~900/1000 times, got {s1_count}"
    );
}

#[test]
fn sequence_switch_blend_containers_and_events_work_deterministically() {
    let mut bank = SoundBankManifest::new("bnk_containers", "Container Modes");
    for id in ["a", "b", "c", "wind_low", "wind_high"] {
        bank.sounds
            .push(make_sound(id, &format!("audio/{id}.wav"), "sfx"));
    }

    let make_seq = |id: &str, mode: SequenceMode, reset_after_s: Option<f64>| ContainerDef {
        id: id.to_string(),
        bus_override: None,
        volume_db: 0.0,
        volume_random_db: RangeF32::zero(),
        pitch_semitones: 0.0,
        pitch_random_semitones: RangeF32::zero(),
        voice_rules_override: None,
        kind: ContainerKind::Sequence {
            mode,
            reset_after_s,
            children: vec![
                SequenceChild {
                    target: NodeRef::sound("a"),
                    delay_s: 0.0,
                    volume_offset_db: 0.0,
                    pitch_offset_semitones: 0.0,
                },
                SequenceChild {
                    target: NodeRef::sound("b"),
                    delay_s: 0.05,
                    volume_offset_db: 0.0,
                    pitch_offset_semitones: 0.0,
                },
                SequenceChild {
                    target: NodeRef::sound("c"),
                    delay_s: 0.1,
                    volume_offset_db: 0.0,
                    pitch_offset_semitones: 0.0,
                },
            ],
        },
    };
    bank.containers
        .push(make_seq("seq_loop", SequenceMode::AdvanceLoop, Some(2.0)));
    bank.containers
        .push(make_seq("seq_clamp", SequenceMode::AdvanceClamp, None));
    bank.containers
        .push(make_seq("seq_ping", SequenceMode::PingPong, None));

    let mut branches = BTreeMap::new();
    branches.insert("wood".to_string(), NodeRef::sound("a"));
    branches.insert("metal".to_string(), NodeRef::sound("b"));
    bank.containers.push(ContainerDef {
        id: "sw_surface".to_string(),
        bus_override: None,
        volume_db: 0.0,
        volume_random_db: RangeF32::zero(),
        pitch_semitones: 0.0,
        pitch_random_semitones: RangeF32::zero(),
        voice_rules_override: None,
        kind: ContainerKind::Switch {
            switch_group: "surface".to_string(),
            branches,
            default_target: Some(NodeRef::sound("c")),
        },
    });

    bank.containers.push(ContainerDef {
        id: "blend_wind".to_string(),
        bus_override: None,
        volume_db: 0.0,
        volume_random_db: RangeF32::zero(),
        pitch_semitones: 0.0,
        pitch_random_semitones: RangeF32::zero(),
        voice_rules_override: None,
        kind: ContainerKind::Blend {
            parameter: "wind".to_string(),
            default_value: 0.0,
            tracks: vec![
                BlendTrack {
                    target: NodeRef::sound("wind_low"),
                    gain_curve: Curve::linear([(0.0, 1.0), (0.6, 0.5), (1.0, 0.0)]),
                    volume_offset_db: 0.0,
                    pitch_offset_semitones: 0.0,
                },
                BlendTrack {
                    target: NodeRef::sound("wind_high"),
                    gain_curve: Curve::linear([(0.0, 0.0), (0.5, 0.0), (1.0, 1.0)]),
                    volume_offset_db: 0.0,
                    pitch_offset_semitones: 0.0,
                },
            ],
        },
    });

    bank.events.push(EventDef {
        id: "evt_set_and_play".to_string(),
        cooldown_s: 0.25,
        probability: 1.0,
        actions: vec![
            EventAction::SetSwitch {
                group: "surface".to_string(),
                value: "metal".to_string(),
            },
            EventAction::Play {
                target: NodeRef::container("sw_surface"),
                delay_s: 0.0,
                fade_in_s: 0.1,
                bus_override: Some("world".to_string()),
                volume_offset_db: -2.0,
                pitch_offset_semitones: 0.0,
            },
        ],
    });

    let mut resolver = ContainerResolver::new(7);
    let mut ctx = AudioContext::new();

    // AdvanceLoop + idle timeout reset.
    let seq_ids: Vec<String> = (0..4)
        .map(|i| {
            ctx.now_s = i as f64 * 0.5;
            resolver.resolve_node(&bank, &NodeRef::container("seq_loop"), &ctx)[0]
                .sound_id
                .clone()
        })
        .collect();
    assert_eq!(seq_ids, vec!["a", "b", "c", "a"]);
    // Next would be "b", but wait 5.0s > reset_after_s=2.0 -> resets to "a"!
    ctx.now_s = 10.0;
    assert_eq!(
        resolver.resolve_node(&bank, &NodeRef::container("seq_loop"), &ctx)[0].sound_id,
        "a"
    );

    // AdvanceClamp.
    let clamp_ids: Vec<String> = (0..5)
        .map(|_| {
            resolver.resolve_node(&bank, &NodeRef::container("seq_clamp"), &ctx)[0]
                .sound_id
                .clone()
        })
        .collect();
    assert_eq!(clamp_ids, vec!["a", "b", "c", "c", "c"]);

    // PingPong.
    let ping_ids: Vec<String> = (0..6)
        .map(|_| {
            resolver.resolve_node(&bank, &NodeRef::container("seq_ping"), &ctx)[0]
                .sound_id
                .clone()
        })
        .collect();
    assert_eq!(ping_ids, vec!["a", "b", "c", "b", "a", "b"]);

    // Switch fallback and branch match.
    assert_eq!(
        resolver.resolve_node(&bank, &NodeRef::container("sw_surface"), &ctx)[0].sound_id,
        "c"
    );
    ctx.set_switch("surface", "wood");
    assert_eq!(
        resolver.resolve_node(&bank, &NodeRef::container("sw_surface"), &ctx)[0].sound_id,
        "a"
    );

    // Blend culls silent tracks and emits active crossfade gains.
    ctx.set_rtpc("wind", 0.2);
    let calm = resolver.resolve_node(&bank, &NodeRef::container("blend_wind"), &ctx);
    assert_eq!(calm.len(), 1);
    assert_eq!(calm[0].sound_id, "wind_low");

    ctx.set_rtpc("wind", 0.75);
    let gust = resolver.resolve_node(&bank, &NodeRef::container("blend_wind"), &ctx);
    assert_eq!(gust.len(), 2);
    assert!(gust[0].volume_linear > 0.25 && gust[1].volume_linear > 0.45);

    ctx.set_rtpc("wind", 1.0);
    let storm = resolver.resolve_node(&bank, &NodeRef::container("blend_wind"), &ctx);
    assert_eq!(storm.len(), 1);
    assert_eq!(storm[0].sound_id, "wind_high");

    // Event action ordering (`SetSwitch` before `Play`) + cooldown enforcement.
    ctx.now_s = 1.0;
    let out1 = resolver
        .trigger_event(&bank, "evt_set_and_play", &mut ctx)
        .expect("event exists");
    assert!(out1.triggered);
    assert_eq!(out1.plays[0].sound_id, "b");
    assert_eq!(out1.plays[0].bus, "world");

    ctx.now_s = 1.1; // within 0.25s cooldown
    let out2 = resolver
        .trigger_event(&bank, "evt_set_and_play", &mut ctx)
        .expect("event exists");
    assert!(!out2.triggered);
    assert!(out2.plays.is_empty());

    ctx.now_s = 1.3; // past cooldown
    let out3 = resolver
        .trigger_event(&bank, "evt_set_and_play", &mut ctx)
        .expect("event exists");
    assert!(out3.triggered);
}

// ============================================================================
// 2. Voice Stealing, Concurrency Caps & Virtual Voices
// ============================================================================

#[test]
fn voice_stealing_protects_critical_voices_and_honors_steal_policies() {
    let mut pool = VoicePool::new(3);
    pool.set_bus_limit("sfx", 2);

    // Protected voice on "voice" bus (priority 95).
    let crit_req = VoiceRequest {
        sound_id: "vo_hero".to_string(),
        bus_id: "voice".to_string(),
        emitter_id: Some(1),
        event_id: None,
        volume_db: 0.0,
        distance_m: 0.0,
        occlusion_db: 0.0,
        spatial: SpatialSettings::non_spatial(),
        voice_rules: VoiceRules {
            priority: 95,
            protected: true,
            virtual_voice_behavior: VirtualVoiceBehavior::KeepReal,
            ..VoiceRules::default()
        },
        duration_s: Some(10.0),
        looping: false,
    };
    let VoiceSpawnOutcome::SpawnedReal {
        voice_id: crit_id, ..
    } = pool.spawn(crit_req)
    else {
        panic!("expected protected voice to spawn real");
    };

    // Two spatial SFX voices filling the sfx bus cap (2) and global cap (3).
    let make_sfx = |id: &str, dist: f32, prio: u8, steal: StealBehavior| VoiceRequest {
        sound_id: id.to_string(),
        bus_id: "sfx".to_string(),
        emitter_id: Some(10),
        event_id: None,
        volume_db: 0.0,
        distance_m: dist,
        occlusion_db: 0.0,
        spatial: SpatialSettings {
            min_distance: 2.0,
            max_distance: 50.0,
            ..SpatialSettings::default()
        },
        voice_rules: VoiceRules {
            priority: prio,
            protected: false,
            priority_distance_offset: -30.0,
            steal_behavior: steal,
            virtual_voice_behavior: VirtualVoiceBehavior::Kill,
            ..VoiceRules::default()
        },
        duration_s: Some(5.0),
        looping: false,
    };

    let VoiceSpawnOutcome::SpawnedReal {
        voice_id: near_id, ..
    } = pool.spawn(make_sfx(
        "sfx_near",
        3.0,
        50,
        StealBehavior::KillLowestPriority,
    ))
    else {
        panic!("spawn near");
    };
    pool.step(0.1);
    let VoiceSpawnOutcome::SpawnedReal {
        voice_id: far_id, ..
    } = pool.spawn(make_sfx(
        "sfx_far",
        35.0,
        50,
        StealBehavior::KillLowestPriority,
    ))
    else {
        panic!("spawn far");
    };
    assert_eq!(pool.real_count(), 3);

    // Incoming equal-base-priority close sound steals `sfx_far` (distance lowered its effective priority).
    let VoiceSpawnOutcome::SpawnedReal {
        voice_id: mid_id,
        stolen,
    } = pool.spawn(make_sfx(
        "sfx_mid",
        5.0,
        50,
        StealBehavior::KillLowestPriority,
    ))
    else {
        panic!("expected mid to steal far");
    };
    assert_eq!(stolen.len(), 1);
    assert_eq!(stolen[0].voice_id, far_id);
    assert!(
        pool.voice(crit_id).is_some(),
        "protected voice must survive"
    );
    assert!(pool.voice(near_id).is_some());
    assert!(pool.voice(mid_id).is_some());
    assert!(pool.voice(far_id).is_none());

    // RejectNew refuses instead of stealing.
    let rejected = pool.spawn(make_sfx("sfx_reject", 2.0, 80, StealBehavior::RejectNew));
    assert_eq!(rejected, VoiceSpawnOutcome::RejectedByLimit);

    // Low-priority sound cannot steal higher-priority real voices under KillLowestPriority.
    let low_rejected = pool.spawn(make_sfx(
        "sfx_low",
        10.0,
        10,
        StealBehavior::KillLowestPriority,
    ));
    assert_eq!(low_rejected, VoiceSpawnOutcome::RejectedByLimit);

    // Per-emitter concurrency limit check: cap 1 per emitter allows different emitters!
    let mut conc_pool = VoicePool::new(16);
    let mut req_e1 = make_sfx("gun", 2.0, 70, StealBehavior::KillOldest);
    req_e1.voice_rules.max_instances = Some(1);
    req_e1.voice_rules.limit_scope = LimitScope::PerEmitter;
    req_e1.emitter_id = Some(100);
    let VoiceSpawnOutcome::SpawnedReal { voice_id: g1, .. } = conc_pool.spawn(req_e1.clone())
    else {
        panic!("g1");
    };
    let mut req_e2 = req_e1.clone();
    req_e2.emitter_id = Some(200);
    let VoiceSpawnOutcome::SpawnedReal { stolen: s2, .. } = conc_pool.spawn(req_e2) else {
        panic!("g2");
    };
    assert!(
        s2.is_empty(),
        "different emitter should not steal emitter 100"
    );
    // Second shot from emitter 100 steals g1!
    let VoiceSpawnOutcome::SpawnedReal { stolen: s3, .. } = conc_pool.spawn(req_e1) else {
        panic!("g3");
    };
    assert_eq!(s3.len(), 1);
    assert_eq!(s3[0].voice_id, g1);
}

#[test]
fn virtual_voices_track_playhead_restart_on_real_and_promote_when_audible_or_slot_opens() {
    let mut pool = VoicePool::new(1);

    // Looping ambient sound with ContinueVirtual spawns far beyond max_distance -> Virtual immediately.
    let amb_req = VoiceRequest {
        sound_id: "amb_loop".to_string(),
        bus_id: "ambience".to_string(),
        emitter_id: Some(1),
        event_id: None,
        volume_db: 0.0,
        distance_m: 100.0,
        occlusion_db: 0.0,
        spatial: SpatialSettings {
            min_distance: 2.0,
            max_distance: 40.0,
            ..SpatialSettings::default()
        },
        voice_rules: VoiceRules {
            priority: 30,
            virtual_voice_behavior: VirtualVoiceBehavior::ContinueVirtual,
            below_threshold_db: -60.0,
            ..VoiceRules::default()
        },
        duration_s: Some(4.0),
        looping: true,
    };
    let VoiceSpawnOutcome::SpawnedVirtual { voice_id: amb_id } = pool.spawn(amb_req) else {
        panic!("expected far sound to start virtual");
    };
    assert_eq!(pool.real_count(), 0);
    assert_eq!(pool.virtual_count(), 1);

    // Advance 5.5s -> virtual playhead advances and wraps around 4.0s loop to 1.5s!
    pool.step(5.5);
    assert!((pool.voice(amb_id).unwrap().playhead_s - 1.5).abs() < 1e-6);

    // Move listener close (5.0m) -> voice promotes to Real keeping its synchronized 1.5s playhead!
    assert!(pool.update_spatial(amb_id, 5.0, 0.0));
    let amb = pool.voice(amb_id).unwrap();
    assert_eq!(amb.state, VoiceState::Real);
    assert!((amb.playhead_s - 1.5).abs() < 1e-6);

    // Now spawn a higher-priority short one-shot (1.0s) on the 1-slot pool:
    // `amb_loop` is demoted back to Virtual (not killed!) while the one-shot plays.
    let shot_req = VoiceRequest {
        sound_id: "shot".to_string(),
        bus_id: "sfx".to_string(),
        emitter_id: Some(2),
        event_id: None,
        volume_db: 0.0,
        distance_m: 2.0,
        occlusion_db: 0.0,
        spatial: SpatialSettings::default(),
        voice_rules: VoiceRules {
            priority: 90,
            virtual_voice_behavior: VirtualVoiceBehavior::Kill,
            ..VoiceRules::default()
        },
        duration_s: Some(1.0),
        looping: false,
    };
    let VoiceSpawnOutcome::SpawnedReal { stolen, .. } = pool.spawn(shot_req) else {
        panic!("expected shot to take slot");
    };
    assert_eq!(stolen.len(), 1);
    assert!(stolen[0].demoted_to_virtual);
    assert_eq!(pool.voice(amb_id).unwrap().state, VoiceState::Virtual);

    // Step 1.2s: one-shot finishes, amb_loop auto-promotes back to Real at playhead 1.5 + 1.2 = 2.7s!
    pool.step(1.2);
    let amb_after = pool.voice(amb_id).unwrap();
    assert_eq!(amb_after.state, VoiceState::Real);
    assert!((amb_after.playhead_s - 2.7).abs() < 1e-6);

    // Verify RestartOnReal resets playhead to 0.0 when promoted.
    let mut pool2 = VoicePool::new(1);
    let restart_req = VoiceRequest {
        sound_id: "drone".to_string(),
        bus_id: "ambience".to_string(),
        emitter_id: None,
        event_id: None,
        volume_db: 0.0,
        distance_m: 2.0,
        occlusion_db: 0.0,
        spatial: SpatialSettings::default(),
        voice_rules: VoiceRules {
            priority: 20,
            virtual_voice_behavior: VirtualVoiceBehavior::RestartOnReal,
            ..VoiceRules::default()
        },
        duration_s: Some(10.0),
        looping: true,
    };
    let VoiceSpawnOutcome::SpawnedReal {
        voice_id: drone_id, ..
    } = pool2.spawn(restart_req)
    else {
        panic!("drone");
    };
    pool2.step(2.0);
    assert!((pool2.voice(drone_id).unwrap().playhead_s - 2.0).abs() < 1e-6);
    // Move out of earshot -> Virtual, advance time, move back in -> promoted with playhead reset to 0.0!
    pool2.update_spatial(drone_id, 200.0, 0.0);
    assert_eq!(pool2.voice(drone_id).unwrap().state, VoiceState::Virtual);
    pool2.step(3.0);
    pool2.update_spatial(drone_id, 2.0, 0.0);
    let drone = pool2.voice(drone_id).unwrap();
    assert_eq!(drone.state, VoiceState::Real);
    assert!((drone.playhead_s - 0.0).abs() < 1e-6);

    // Verify Kill below threshold returns CulledBelowThreshold.
    let culled = pool2.spawn(VoiceRequest {
        sound_id: "tiny".to_string(),
        bus_id: "sfx".to_string(),
        emitter_id: None,
        event_id: None,
        volume_db: 0.0,
        distance_m: 500.0,
        occlusion_db: 0.0,
        spatial: SpatialSettings::default(),
        voice_rules: VoiceRules {
            virtual_voice_behavior: VirtualVoiceBehavior::Kill,
            ..VoiceRules::default()
        },
        duration_s: Some(1.0),
        looping: false,
    });
    assert_eq!(culled, VoiceSpawnOutcome::CulledBelowThreshold);
}

// ============================================================================
// 3. Mix Bus Graph, Sends, Ducking Envelopes, Snapshots & LUFS Checker
// ============================================================================

#[test]
fn mix_bus_hierarchy_mute_solo_and_pre_post_fader_sends() {
    let mut graph = MixBusGraph::standard_aaa();
    // Add a pre-fader send on `sfx` in addition to its existing post-fader send.
    graph
        .buses
        .iter_mut()
        .find(|b| b.id == "sfx")
        .unwrap()
        .sends
        .push(BusSend {
            target_bus: "reverb_aux".to_string(),
            gain_db: -6.0,
            tap: SendTap::PreFader,
            muted: false,
        });

    let mut mix = MixRuntime::new(graph);
    mix.set_bus_trim_db("master", -2.0);
    mix.set_bus_trim_db("sfx", -6.0);
    let eval = mix.evaluate();

    // `world` (-1.5) -> `sfx` (0 - 6) -> `master` (0 - 2) = -9.5 dB.
    assert!((eval.buses["world"].effective_gain_db - (-9.5)).abs() < 1e-4);

    // PreFader send ignores sfx local fader (-6 dB) while PostFader includes it.
    let pre = eval
        .sends
        .iter()
        .find(|s| s.source_bus == "sfx" && s.tap == SendTap::PreFader)
        .unwrap();
    let post = eval
        .sends
        .iter()
        .find(|s| s.source_bus == "sfx" && s.tap == SendTap::PostFader)
        .unwrap();
    // PreFader: 1.0 * db(-6) * db(-2 master) = db(-8).
    assert!((pre.effective_gain_linear - db_to_linear(-8.0)).abs() < 1e-4);
    // PostFader: db(-6 sfx) * db(-14 send) * db(-2 master) = db(-22).
    assert!((post.effective_gain_linear - db_to_linear(-22.0)).abs() < 1e-4);

    // Muting parent `sfx` mutes children `player` and `world`.
    mix.set_bus_muted("sfx", true);
    let eval_muted = mix.evaluate();
    assert!(!eval_muted.buses["sfx"].audible);
    assert!(!eval_muted.buses["player"].audible);
    assert!(!eval_muted.buses["world"].audible);
    assert!(eval_muted.buses["music"].audible);

    // Unmute sfx, solo `player`: `player`, its ancestor `sfx`, and `master` stay audible; `music` & `world` mute.
    mix.set_bus_muted("sfx", false);
    mix.set_bus_solo("player", true);
    let eval_solo = mix.evaluate();
    assert!(eval_solo.buses["player"].audible);
    assert!(eval_solo.buses["sfx"].audible);
    assert!(eval_solo.buses["master"].audible);
    assert!(!eval_solo.buses["music"].audible);
    assert!(!eval_solo.buses["world"].audible);
}

#[test]
fn ducking_envelopes_follow_attack_hold_release_and_are_step_size_invariant() {
    let run_duck_sim = |dt: f64| -> (f32, f32, f32, f32) {
        let mut mix = MixRuntime::new(MixBusGraph::standard_aaa());
        let mut loud_vo = BTreeMap::new();
        loud_vo.insert("voice".to_string(), -12.0);
        let silent = BTreeMap::new();

        // 0.16s attack (4 * tau where tau=0.04s -> ~98% toward -6 dB).
        let steps_atk = (0.16 / dt).round() as usize;
        let mut after_attack = 0.0;
        for _ in 0..steps_atk {
            after_attack = mix.step(dt, &loud_vo).buses["music"].duck_db;
        }

        // 0.10s hold (below hold_s=0.15s -> envelope must stay pinned near attack value!).
        let steps_hold = (0.10 / dt).round() as usize;
        let mut during_hold = 0.0;
        for _ in 0..steps_hold {
            during_hold = mix.step(dt, &silent).buses["music"].duck_db;
        }

        // 0.30s more silence (0.05s remaining hold + 0.25s = 1 release tau -> recovers ~63% toward 0 dB).
        let steps_rel = (0.30 / dt).round() as usize;
        let mut mid_release = 0.0;
        for _ in 0..steps_rel {
            mid_release = mix.step(dt, &silent).buses["music"].duck_db;
        }

        // 2.0s more silence -> full recovery back to ~0.0 dB.
        let steps_done = (2.0 / dt).round() as usize;
        let mut recovered = 0.0;
        for _ in 0..steps_done {
            recovered = mix.step(dt, &silent).buses["music"].duck_db;
        }

        (after_attack, during_hold, mid_release, recovered)
    };

    let (atk_fine, hold_fine, rel_fine, done_fine) = run_duck_sim(0.01);
    let (atk_coarse, hold_coarse, rel_coarse, done_coarse) = run_duck_sim(0.05);

    assert!((-6.01..-5.5).contains(&atk_fine), "attack got {atk_fine}");
    assert!(
        (hold_fine - atk_fine).abs() < 1e-4,
        "envelope must hold steady during hold_s: atk={atk_fine}, hold={hold_fine}"
    );
    assert!(
        (-2.5..-1.8).contains(&rel_fine),
        "1 release tau should recover ~63% of -6 dB (~-2.1 dB), got {rel_fine}"
    );
    assert!(
        done_fine.abs() < 0.02,
        "should fully release to 0 dB, got {done_fine}"
    );

    // Step-size invariance across 10ms vs 50ms ticks.
    assert!((atk_fine - atk_coarse).abs() < 0.15);
    assert!((hold_fine - hold_coarse).abs() < 0.15);
    assert!((rel_fine - rel_coarse).abs() < 0.15);
    assert!((done_fine - done_coarse).abs() < 0.05);
}

#[test]
fn mix_snapshot_transitions_smoothly_and_retargets_without_discontinuity() {
    let mut mix = MixRuntime::new(MixBusGraph::standard_aaa());
    let silent = BTreeMap::new();

    assert!(mix.transition_to_snapshot("pause_menu", Some(0.4)));
    let mid = mix.step(0.2, &silent);
    assert!((mid.snapshot_progress - 0.5).abs() < 1e-5);
    // SCurve at t=0.5 equals 0.5 -> sfx gain_db_offset = -9.0 dB.
    assert!((mid.buses["sfx"].snapshot_offset_db - (-9.0)).abs() < 1e-3);
    assert!(mid.buses["sfx"].lpf_hz.is_some());

    // Mid-transition retarget back to gameplay_default starts from -9.0 dB (no jump!).
    assert!(mix.transition_to_snapshot("gameplay_default", Some(0.4)));
    let start_back = mix.evaluate();
    assert!((start_back.buses["sfx"].snapshot_offset_db - (-9.0)).abs() < 1e-3);

    let half_back = mix.step(0.2, &silent);
    assert!((half_back.buses["sfx"].snapshot_offset_db - (-4.5)).abs() < 1e-3);

    let done = mix.step(0.2, &silent);
    assert!((done.buses["sfx"].snapshot_offset_db - 0.0).abs() < 1e-4);
    assert!(done.buses["sfx"].lpf_hz.is_none());
}

#[test]
fn lufs_standards_and_compliance_checker_report_coded_diagnostics() {
    let graph = MixBusGraph::standard_aaa();
    assert_eq!(
        LoudnessStandard::SonyAswgR001Console.target().target_lufs,
        -24.0
    );
    assert_eq!(
        LoudnessStandard::SonyAswgR001Portable.target().target_lufs,
        -18.0
    );
    assert_eq!(
        LoudnessStandard::EbuR128Broadcast.target().target_lufs,
        -23.0
    );
    assert_eq!(LoudnessStandard::AtscA85.target().max_true_peak_dbtp, -2.0);

    // Passing master mix.
    let ok = graph.check_bus_loudness(
        "master",
        &LoudnessMetadata {
            integrated_lufs: -23.4,
            short_term_max_lufs: Some(-18.0),
            true_peak_dbtp: -1.6,
            loudness_range_lu: Some(11.0),
        },
    );
    assert!(ok.passed);
    assert!(ok.report.ok);
    assert!(ok.report.diagnostics.is_empty());

    // Failing mix: too loud (-18 LUFS), true peak clipping (-0.2 dBTP), and LRA > 18 LU.
    let bad = graph.check_bus_loudness(
        "master",
        &LoudnessMetadata {
            integrated_lufs: -18.0,
            short_term_max_lufs: Some(-11.0),
            true_peak_dbtp: -0.2,
            loudness_range_lu: Some(22.5),
        },
    );
    assert!(!bad.passed);
    assert!(
        !bad.report.ok,
        "true peak violation must make report.ok = false"
    );
    assert!((bad.recommended_trim_db - (-6.0)).abs() < 1e-4);
    let codes: HashSet<&str> = bad.report.diagnostics.iter().map(|d| d.code).collect();
    assert!(codes.contains("AE-SND-0301"));
    assert!(codes.contains("AE-SND-0302"));
    assert!(codes.contains("AE-SND-0303"));
}

// ============================================================================
// 4. Adaptive Music Quantization, Stingers, Vertical Layers & Timeline Script
// ============================================================================

fn build_120bpm_music_fixture(sync_at: Quantization, bridge: bool) -> AdaptiveMusicSystem {
    let mut custom_cues = BTreeMap::new();
    custom_cues.insert("mid_cue".to_string(), 8.0); // bar 3 beat 1 at 4.0s

    let mut segments = vec![
        MusicSegment {
            id: "seg_a".to_string(),
            tempo_bpm: 120.0, // 0.5s/beat, 2.0s/bar
            time_signature: TimeSignature {
                beats_per_bar: 4,
                beat_unit: 4,
            },
            bars: 4, // 16 beats = 8.0s
            entry_beat: 0.0,
            exit_beat: None,
            custom_cues,
            stems: vec![MusicStem {
                id: "pad".to_string(),
                sound_id: "snd_pad".to_string(),
                base_gain_db: 0.0,
                rtpc_curves: Vec::new(),
            }],
        },
        MusicSegment {
            id: "seg_b".to_string(),
            tempo_bpm: 120.0,
            time_signature: TimeSignature {
                beats_per_bar: 4,
                beat_unit: 4,
            },
            bars: 4,
            entry_beat: 0.0,
            exit_beat: None,
            custom_cues: BTreeMap::new(),
            stems: vec![
                MusicStem {
                    id: "drums".to_string(),
                    sound_id: "snd_drums".to_string(),
                    base_gain_db: 0.0,
                    rtpc_curves: Vec::new(),
                },
                MusicStem {
                    id: "lead".to_string(),
                    sound_id: "snd_lead".to_string(),
                    base_gain_db: 0.0,
                    rtpc_curves: vec![StemRtpcCurve {
                        parameter: "intensity".to_string(),
                        units: CurveUnits::LinearGain,
                        curve: Curve::linear([(0.0, 0.0), (1.0, 1.0)]),
                    }],
                },
            ],
        },
    ];

    if bridge {
        segments.push(MusicSegment {
            id: "seg_fill".to_string(),
            tempo_bpm: 120.0,
            time_signature: TimeSignature::default(),
            bars: 1, // 2.0s bridge
            entry_beat: 0.0,
            exit_beat: None,
            custom_cues: BTreeMap::new(),
            stems: vec![MusicStem {
                id: "fill".to_string(),
                sound_id: "snd_fill".to_string(),
                base_gain_db: 0.0,
                rtpc_curves: Vec::new(),
            }],
        });
    }

    AdaptiveMusicSystem {
        schema: ADAPTIVE_MUSIC_SCHEMA.to_string(),
        schema_version: ADAPTIVE_MUSIC_SCHEMA_VERSION,
        id: "mus_test".to_string(),
        name: "120 BPM Fixture".to_string(),
        rtpcs: vec![RtpcParameter {
            id: "intensity".to_string(),
            min: 0.0,
            max: 1.0,
            default: 0.0,
            slew_rate_per_s: Some(1.0),
        }],
        segments,
        states: vec![
            MusicState {
                id: "state_a".to_string(),
                segments: vec!["seg_a".to_string()],
                playlist_mode: PlaylistMode::Loop,
                weights: Vec::new(),
            },
            MusicState {
                id: "state_b".to_string(),
                segments: vec!["seg_b".to_string()],
                playlist_mode: PlaylistMode::Loop,
                weights: Vec::new(),
            },
        ],
        transitions: vec![TransitionRule {
            id: "a_to_b".to_string(),
            from_state: Some("state_a".to_string()),
            to_state: Some("state_b".to_string()),
            sync_at,
            fade_out: FadeSpec {
                duration_s: 1.0,
                shape: FadeShape::EqualPower,
            },
            fade_in: FadeSpec {
                duration_s: 1.0,
                shape: FadeShape::EqualPower,
            },
            transition_segment: bridge.then(|| "seg_fill".to_string()),
            destination_entry: EntryMode::EntryCue,
        }],
        stingers: vec![MusicStinger {
            id: "hit".to_string(),
            sound_id: "snd_hit".to_string(),
            sync_at: Quantization::NextBeat,
            gain_db: 0.0,
            duration_s: 1.0,
            duck_music_db: Some(-6.0),
            allow_overlap: false,
        }],
        default_state: Some("state_a".to_string()),
    }
}

#[test]
fn transitions_quantize_exactly_on_beat_bar_grid_exit_and_custom_cue() {
    let cases = [
        (Quantization::Immediate, 0.70, 0.70),
        (
            Quantization::NextGrid {
                subdivision_beats: 0.5,
            },
            0.60,
            0.75,
        ), // 8th note = 0.25s
        (Quantization::NextBeat, 0.70, 1.00), // beat 3 = 1.0s
        (Quantization::NextBar, 0.70, 2.00),  // bar 2 = 2.0s
        (
            Quantization::CustomCue {
                name: "mid_cue".to_string(),
            },
            0.70,
            4.00,
        ),
        (Quantization::ExitCue, 0.70, 8.00), // 4 bars = 8.0s
    ];

    for (quant, req_t, expected_sync_t) in cases {
        let sys = build_120bpm_music_fixture(quant.clone(), false);
        let script = ParameterScript {
            initial_state: Some("state_a".to_string()),
            initial_rtpcs: BTreeMap::new(),
            commands: vec![ScriptCommand::SetState {
                time_s: req_t,
                state: "state_b".to_string(),
            }],
            duration_s: 10.0,
            sample_step_s: 0.5,
        };
        let schedule = AdaptiveMusicScheduler::schedule_script(sys, &script, 1);
        assert_eq!(schedule.transitions.len(), 1, "quant={quant:?}");
        let tr = &schedule.transitions[0];
        assert!(
            (tr.sync_time_s - expected_sync_t).abs() < 1e-6,
            "quant={quant:?}: expected sync at {expected_sync_t}s, got {}s",
            tr.sync_time_s
        );
    }
}

#[test]
fn music_bridge_equal_power_crossfade_stinger_ducking_and_rtpc_slew() {
    // 1. Equal-power crossfade midpoint check (no bridge): in^2 + out^2 == 1.0.
    let sys_xfade = build_120bpm_music_fixture(Quantization::NextBeat, false);
    let script_xfade = ParameterScript {
        initial_state: Some("state_a".to_string()),
        initial_rtpcs: BTreeMap::new(),
        commands: vec![
            ScriptCommand::SetState {
                time_s: 0.6,
                state: "state_b".to_string(),
            },
            ScriptCommand::SetRtpc {
                time_s: 1.0,
                parameter: "intensity".to_string(),
                value: 1.0,
            },
        ],
        duration_s: 3.0,
        sample_step_s: 0.25,
    };
    let sched = AdaptiveMusicScheduler::schedule_script(sys_xfade, &script_xfade, 1);
    // Sync fires at t=1.0s; fade duration is 1.0s -> midpoint at t=1.5s.
    let mid = sched
        .timeline
        .iter()
        .find(|p| (p.time_s - 1.5).abs() < 1e-6)
        .expect("t=1.5s sample");
    let in_gain = mid.layer_gains["drums"];
    let out_gain = mid
        .outgoing_segment
        .as_ref()
        .expect("outgoing active")
        .fade_gain;
    assert!(
        (in_gain * in_gain + out_gain * out_gain - 1.0).abs() < 1e-4,
        "equal power crossfade must conserve power: in={in_gain}, out={out_gain}"
    );
    // RTPC `intensity` had slew_rate = 1.0/s starting at t=1.0 -> at t=1.5 it is 0.5, at t=2.0 it is 1.0!
    assert!((mid.rtpc_values["intensity"] - 0.5).abs() < 1e-4);
    assert!(
        (mid.layer_gains["lead"] - 0.5 * in_gain).abs() < 1e-4,
        "vertical lead stem must track slewed RTPC * fade_in"
    );
    let settled = sched
        .timeline
        .iter()
        .find(|p| (p.time_s - 2.5).abs() < 1e-6)
        .expect("t=2.5s sample");
    assert!((settled.layer_gains["lead"] - 1.0).abs() < 1e-4);

    // 2. Bridge segment + beat-quantized stinger with music ducking.
    let sys_bridge = build_120bpm_music_fixture(Quantization::NextBeat, true);
    let script_bridge = ParameterScript {
        initial_state: Some("state_a".to_string()),
        initial_rtpcs: BTreeMap::new(),
        commands: vec![
            ScriptCommand::TriggerStinger {
                time_s: 0.2,
                stinger: "hit".to_string(),
            },
            ScriptCommand::SetState {
                time_s: 1.6,
                state: "state_b".to_string(),
            },
        ],
        duration_s: 6.0,
        sample_step_s: 0.25,
    };
    let sb = AdaptiveMusicScheduler::schedule_script(sys_bridge, &script_bridge, 1);

    // Stinger requested at 0.2s (120 BPM) quantizes to beat 2 = 0.5s and ducks music by -6 dB!
    assert_eq!(sb.stingers.len(), 1);
    assert!((sb.stingers[0].fire_time_s - 0.5).abs() < 1e-6);
    let during_stinger = sb
        .timeline
        .iter()
        .find(|p| (p.time_s - 0.75).abs() < 1e-6)
        .unwrap();
    assert_eq!(during_stinger.active_stingers, vec!["hit"]);
    assert!((during_stinger.layer_gains["pad"] - db_to_linear(-6.0)).abs() < 1e-4);

    // Transition requested at 1.6s -> sync at 2.0s -> 1-bar bridge (2.0s) -> destination enters at 4.0s!
    assert_eq!(sb.transitions.len(), 1);
    let tr = &sb.transitions[0];
    assert!((tr.sync_time_s - 2.0).abs() < 1e-6);
    assert!((tr.destination_start_s - 4.0).abs() < 1e-6);
    assert_eq!(tr.transition_segment.as_deref(), Some("seg_fill"));

    let during_bridge = sb
        .timeline
        .iter()
        .find(|p| (p.time_s - 3.0).abs() < 1e-6)
        .unwrap();
    assert_eq!(during_bridge.segment_id.as_deref(), Some("seg_fill"));
    assert!(during_bridge.in_transition_segment);

    let after_bridge = sb
        .timeline
        .iter()
        .find(|p| (p.time_s - 5.0).abs() < 1e-6)
        .unwrap();
    assert_eq!(after_bridge.state.as_deref(), Some("state_b"));
    assert_eq!(after_bridge.segment_id.as_deref(), Some("seg_b"));
    assert!(!after_bridge.in_transition_segment);
}

#[test]
fn sample_adaptive_music_explore_stealth_combat_validates_and_schedules_deterministically() {
    let music = load_sample_music();
    let report = validate_music_system(&music, None);
    assert!(
        report.ok && report.diagnostics.is_empty(),
        "sample adaptive music must validate cleanly: {report}"
    );

    let script = ParameterScript {
        initial_state: Some("explore".to_string()),
        initial_rtpcs: BTreeMap::new(),
        commands: vec![
            ScriptCommand::SetRtpc {
                time_s: 2.0,
                parameter: "tension".to_string(),
                value: 0.8,
            },
            ScriptCommand::SetState {
                time_s: 3.1,
                state: "stealth".to_string(),
            },
            ScriptCommand::SetRtpc {
                time_s: 6.0,
                parameter: "stealth_proximity".to_string(),
                value: 0.9,
            },
            ScriptCommand::TriggerStinger {
                time_s: 8.1,
                stinger: "stinger_enemy_spotted".to_string(),
            },
            ScriptCommand::SetState {
                time_s: 8.2,
                state: "combat".to_string(),
            },
            ScriptCommand::SetRtpc {
                time_s: 11.0,
                parameter: "combat_intensity".to_string(),
                value: 1.0,
            },
            ScriptCommand::SetState {
                time_s: 15.0,
                state: "explore".to_string(),
            },
        ],
        duration_s: 20.0,
        sample_step_s: 0.25,
    };

    let run1 = AdaptiveMusicScheduler::schedule_script(music.clone(), &script, 1337);
    let run2 = AdaptiveMusicScheduler::schedule_script(music, &script, 1337);
    assert_eq!(
        run1, run2,
        "adaptive music schedule must be bit-deterministic"
    );

    // Verify full explore -> stealth -> combat (via bridge) -> explore progression.
    let targets: Vec<&str> = run1
        .transitions
        .iter()
        .map(|t| t.to_state.as_str())
        .collect();
    assert_eq!(targets, vec!["stealth", "combat", "explore"]);
    assert_eq!(
        run1.transitions[1].transition_segment.as_deref(),
        Some("seg_bridge_combat_hit")
    );
    assert_eq!(run1.stingers.len(), 1);
    assert_eq!(run1.stingers[0].stinger_id, "stinger_enemy_spotted");

    // Verify combat climax choir layer becomes audible once combat_intensity reaches 1.0.
    let climax = run1
        .timeline
        .iter()
        .find(|p| p.segment_id.as_deref() == Some("seg_combat_main") && p.time_s >= 13.0)
        .expect("combat climax point");
    assert!(
        climax.layer_gains["choir_climax"] > 0.7,
        "choir_climax should rise at full combat_intensity, got {:?}",
        climax.layer_gains
    );
}

// ============================================================================
// 5. Sample Sound Bank & Coded Validation Failures (AE-SND-*)
// ============================================================================

#[test]
fn sample_combat_soundbank_loads_validates_roundtrips_and_triggers_events() {
    let bank = load_sample_bank();
    let mut catalog = MemoryAssetCatalog::new();
    for s in &bank.sounds {
        catalog.add_asset_with_frames(&s.asset_path, s.total_frames.unwrap_or(48_000));
    }

    let report = validate_bank(&bank, Some(&catalog), None);
    assert!(
        report.ok && report.diagnostics.is_empty(),
        "sample combat soundbank must validate with zero findings: {report}"
    );

    // JSON round-trip.
    let serialized = bank.to_json_pretty().expect("serialize");
    let reparsed = SoundBankManifest::from_json_str(&serialized).expect("reparse");
    assert_eq!(bank, reparsed);

    // Exercise every sample event deterministically.
    let mut resolver = ContainerResolver::new(2026);
    let mut ctx = AudioContext::new().with_time(0.0);
    ctx.set_switch("surface", "metal");
    ctx.set_rtpc("wind_speed", 0.85);

    let rifle = resolver
        .trigger_event(&bank, "evt_rifle_fire", &mut ctx)
        .unwrap();
    assert!(rifle.triggered && rifle.plays.len() == 1);
    assert_eq!(rifle.plays[0].bus, "player");

    let step = resolver
        .trigger_event(&bank, "evt_footstep", &mut ctx)
        .unwrap();
    assert!(step.plays[0].sound_id.starts_with("snd_step_metal_"));

    let wind = resolver
        .trigger_event(&bank, "evt_start_wind_ambience", &mut ctx)
        .unwrap();
    assert_eq!(wind.plays.len(), 2);

    let combat = resolver
        .trigger_event(&bank, "evt_enter_combat", &mut ctx)
        .unwrap();
    assert_eq!(combat.music_states, vec!["combat"]);
    assert_eq!(combat.stingers, vec!["stinger_enemy_spotted"]);
    assert_eq!(combat.plays[0].sound_id, "snd_vo_contact_spotted");
}

#[test]
fn validation_catches_missing_files_loop_ranges_circular_containers_and_bank_cycles() {
    // 1. Parse error -> AE-SND-0001.
    let parse_err = parse_bank_json("broken.json", "{not valid json").unwrap_err();
    assert!(!parse_err.ok);
    assert_eq!(parse_err.diagnostics[0].code, "AE-SND-0001");

    // 2. Bank with schema version mismatch, missing file, traversal path, out-of-range loops,
    //    circular containers (A -> B -> A), unresolved ref, bad spatial range, and empty container.
    let mut bad_bank = SoundBankManifest::new("bnk_bad", "Bad Bank");
    bad_bank.schema_version = 99;
    bad_bank.bus_graph = Some(MixBusGraph::standard_aaa());

    let mut s_missing = make_sound("s_missing", "audio/does_not_exist.wav", "sfx");
    s_missing.loop_points = Some(LoopPoints {
        enabled: true,
        start_frame: 10_000,
        end_frame: 60_000, // exceeds total_frames=48_000!
    });
    bad_bank.sounds.push(s_missing);

    let mut s_escape = make_sound("s_escape", "../secret.wav", "nonexistent_bus");
    s_escape.loop_points = Some(LoopPoints {
        enabled: true,
        start_frame: 20_000,
        end_frame: 10_000, // inverted!
    });
    s_escape.spatial = Some(SpatialSettings {
        min_distance: 20.0,
        max_distance: 5.0, // inverted!
        spread_deg: 500.0, // > 360!
        ..SpatialSettings::default()
    });
    bad_bank.sounds.push(s_escape);

    // Circular containers: c_a -> c_b -> c_a.
    bad_bank.containers.push(ContainerDef {
        id: "c_a".to_string(),
        bus_override: None,
        volume_db: 0.0,
        volume_random_db: RangeF32::zero(),
        pitch_semitones: 0.0,
        pitch_random_semitones: RangeF32::zero(),
        voice_rules_override: None,
        kind: ContainerKind::Random {
            avoid_repeat_count: 0,
            children: vec![WeightedChild {
                target: NodeRef::container("c_b"),
                weight: 1.0,
                volume_offset_db: 0.0,
                pitch_offset_semitones: 0.0,
            }],
        },
    });
    bad_bank.containers.push(ContainerDef {
        id: "c_b".to_string(),
        bus_override: None,
        volume_db: 0.0,
        volume_random_db: RangeF32::zero(),
        pitch_semitones: 0.0,
        pitch_random_semitones: RangeF32::zero(),
        voice_rules_override: None,
        kind: ContainerKind::Sequence {
            mode: SequenceMode::AdvanceLoop,
            reset_after_s: None,
            children: vec![SequenceChild {
                target: NodeRef::container("c_a"),
                delay_s: 0.0,
                volume_offset_db: 0.0,
                pitch_offset_semitones: 0.0,
            }],
        },
    });
    bad_bank.containers.push(ContainerDef {
        id: "c_empty".to_string(),
        bus_override: None,
        volume_db: 0.0,
        volume_random_db: RangeF32::zero(),
        pitch_semitones: 0.0,
        pitch_random_semitones: RangeF32::zero(),
        voice_rules_override: None,
        kind: ContainerKind::Random {
            avoid_repeat_count: 0,
            children: Vec::new(),
        },
    });

    bad_bank.events.push(EventDef {
        id: "evt_bad".to_string(),
        cooldown_s: 0.0,
        probability: 1.0,
        actions: vec![EventAction::Play {
            target: NodeRef::sound("ghost_sound"),
            delay_s: 0.0,
            fade_in_s: 0.0,
            bus_override: None,
            volume_offset_db: 0.0,
            pitch_offset_semitones: 0.0,
        }],
    });

    let empty_catalog = MemoryAssetCatalog::new();
    let report = validate_bank(&bad_bank, Some(&empty_catalog), None);
    assert!(!report.ok);
    let codes: HashSet<&str> = report.diagnostics.iter().map(|d| d.code).collect();
    for expected in [
        "AE-SND-0002", // unsupported schema version
        "AE-SND-0101", // missing / escaping asset file
        "AE-SND-0102", // loop points out of range / inverted
        "AE-SND-0103", // circular container
        "AE-SND-0104", // unresolved ref (bus + ghost_sound)
        "AE-SND-0105", // invalid spatial range
        "AE-SND-0106", // empty container warning
    ] {
        assert!(
            codes.contains(expected),
            "expected diagnostic {expected}, got {codes:?}"
        );
    }

    // Even if someone resolves a cyclic container without validating first, resolver terminates cleanly.
    let mut resolver = ContainerResolver::new(1);
    let cyclic_out =
        resolver.resolve_node(&bad_bank, &NodeRef::container("c_a"), &AudioContext::new());
    assert!(cyclic_out.is_empty());

    // 3. Bank dependency cycle + missing dependency + version mismatch.
    let mut b1 = SoundBankManifest::new("bnk_1", "Bank 1");
    b1.dependencies.push(BankDependency {
        bank_id: "bnk_2".to_string(),
        min_version: 2, // bnk_2 is v1 -> AE-SND-0003
        required: true,
    });
    b1.dependencies.push(BankDependency {
        bank_id: "bnk_missing".to_string(),
        min_version: 1,
        required: true,
    });
    let mut b2 = SoundBankManifest::new("bnk_2", "Bank 2");
    b2.dependencies.push(BankDependency {
        bank_id: "bnk_1".to_string(),
        min_version: 1,
        required: true,
    });
    let set_report = validate_bank_set(&[b1, b2], None, None);
    assert!(!set_report.ok);
    let set_codes: HashSet<&str> = set_report.diagnostics.iter().map(|d| d.code).collect();
    assert!(set_codes.contains("AE-SND-0003"));
    assert!(set_codes.contains("AE-SND-0004"));

    // 4. Bus graph validation failures: missing master, routing cycle via sends, self-duck rule.
    let bad_graph = MixBusGraph {
        buses: vec![
            MixBusDef {
                id: "aux_a".to_string(),
                parent: Some("aux_b".to_string()),
                gain_db: 0.0,
                lpf_hz: None,
                muted: false,
                solo: false,
                max_voices: None,
                sends: vec![BusSend {
                    target_bus: "aux_b".to_string(),
                    gain_db: -6.0,
                    tap: SendTap::PostFader,
                    muted: false,
                }],
                loudness_target: None,
            },
            MixBusDef {
                id: "aux_b".to_string(),
                parent: Some("aux_a".to_string()),
                gain_db: 0.0,
                lpf_hz: None,
                muted: false,
                solo: false,
                max_voices: None,
                sends: Vec::new(),
                loudness_target: None,
            },
        ],
        duck_rules: vec![DuckRule {
            id: "self_duck".to_string(),
            trigger_bus: "aux_a".to_string(),
            target_bus: "aux_a".to_string(),
            threshold_db: -30.0,
            duck_db: 3.0, // positive duck_db is invalid!
            attack_s: 0.05,
            hold_s: 0.0,
            release_s: 0.2,
        }],
        duck_combine_mode: DuckCombineMode::MaxAttenuation,
        snapshots: Vec::new(),
        loudness_standard: LoudnessStandard::SonyAswgR001Console,
    };
    let bus_rep = validate_bus_graph(&bad_graph);
    assert!(!bus_rep.ok);
    let bus_codes: HashSet<&str> = bus_rep.diagnostics.iter().map(|d| d.code).collect();
    assert!(bus_codes.contains("AE-SND-0201"));
    assert!(bus_codes.contains("AE-SND-0202"));
    assert!(bus_codes.contains("AE-SND-0203"));

    // 5. Music validation failures: invalid BPM + unsorted RTPC curve.
    let mut bad_music = build_120bpm_music_fixture(
        Quantization::NextGrid {
            subdivision_beats: 0.0,
        },
        false,
    );
    bad_music.segments[0].tempo_bpm = -10.0;
    bad_music.segments[1].stems[1].rtpc_curves[0].curve = Curve::linear([(1.0, 1.0), (0.0, 0.0)]);
    let mus_rep = validate_music_system(&bad_music, None);
    assert!(!mus_rep.ok);
    let mus_codes: HashSet<&str> = mus_rep.diagnostics.iter().map(|d| d.code).collect();
    assert!(mus_codes.contains("AE-SND-0401"));
    assert!(mus_codes.contains("AE-SND-0402"));
}

// ============================================================================
// 6. Additional Edge-Case Coverage (Attenuation, Fade Shapes, Sum Duck, Playlists)
// ============================================================================

#[test]
fn attenuation_curves_fade_shapes_and_duck_sum_mode() {
    let curves = [
        AttenuationCurve::InverseDistance,
        AttenuationCurve::Linear,
        AttenuationCurve::Logarithmic,
        AttenuationCurve::Exponential { power: 2.0 },
        AttenuationCurve::Custom {
            curve: Curve::smooth([(0.0, 1.0), (0.5, 0.4), (1.0, 0.0)]),
        },
    ];
    for curve in &curves {
        assert!((curve.eval(1.0, 2.0, 20.0) - 1.0).abs() < 1e-5);
        assert!(curve.eval(10.0, 2.0, 20.0) > 0.0 && curve.eval(10.0, 2.0, 20.0) < 1.0);
        assert!((curve.eval(25.0, 2.0, 20.0) - 0.0).abs() < 1e-5);
        assert_eq!(curve.eval(f32::NAN, 2.0, 20.0), 0.0);
    }

    let mut sp = SpatialSettings {
        spread_deg: 0.0,
        ..SpatialSettings::default()
    };
    assert!((sp.spread_pan_focus() - 1.0).abs() < 1e-5);
    sp.spread_deg = 180.0;
    assert!((sp.spread_pan_focus() - 0.5).abs() < 1e-5);
    sp.spread_deg = 360.0;
    assert!((sp.spread_pan_focus() - 0.0).abs() < 1e-5);

    for shape in [
        FadeShape::Linear,
        FadeShape::EqualPower,
        FadeShape::Logarithmic,
        FadeShape::Exponential,
        FadeShape::SCurve,
    ] {
        assert!((shape.eval_in(0.0) - 0.0).abs() < 1e-5);
        assert!((shape.eval_in(1.0) - 1.0).abs() < 1e-5);
        assert!((shape.eval_out(0.0) - 1.0).abs() < 1e-5);
        assert!((shape.eval_out(1.0) - 0.0).abs() < 1e-5);
        let mid_in = shape.eval_in(0.5);
        assert!((0.0..=1.0).contains(&mid_in));
    }

    // DuckCombineMode::Sum sums voice->ambience (-4 dB) + sfx->ambience (-2.5 dB) = -6.5 dB.
    let mut graph_sum = MixBusGraph::standard_aaa();
    graph_sum.duck_combine_mode = DuckCombineMode::Sum;
    let mut mix_sum = MixRuntime::new(graph_sum);
    let mut mix_max = MixRuntime::new(MixBusGraph::standard_aaa());
    let mut loud = BTreeMap::new();
    loud.insert("voice".to_string(), -10.0);
    loud.insert("sfx".to_string(), -10.0);
    for _ in 0..40 {
        mix_sum.step(0.02, &loud);
        mix_max.step(0.02, &loud);
    }
    let duck_sum = mix_sum.evaluate().buses["ambience"].duck_db;
    let duck_max = mix_max.evaluate().buses["ambience"].duck_db;
    assert!(
        (duck_sum - (-6.5)).abs() < 0.05,
        "Sum mode should reach -6.5 dB, got {duck_sum}"
    );
    assert!(
        (duck_max - (-4.0)).abs() < 0.05,
        "MaxAttenuation mode should reach -4.0 dB, got {duck_max}"
    );
}

#[test]
fn voice_steal_quietest_farthest_and_stop_scopes() {
    let mut pool = VoicePool::new(2);
    let req = |id: &str, bus: &str, evt: &str, vol_db: f32, dist: f32, steal: StealBehavior| {
        VoiceRequest {
            sound_id: id.to_string(),
            bus_id: bus.to_string(),
            emitter_id: None,
            event_id: Some(evt.to_string()),
            volume_db: vol_db,
            distance_m: dist,
            occlusion_db: 0.0,
            spatial: SpatialSettings {
                min_distance: 1.0,
                max_distance: 100.0,
                ..SpatialSettings::default()
            },
            voice_rules: VoiceRules {
                priority: 50,
                steal_behavior: steal,
                virtual_voice_behavior: VirtualVoiceBehavior::Kill,
                ..VoiceRules::default()
            },
            duration_s: Some(10.0),
            looping: false,
        }
    };

    let VoiceSpawnOutcome::SpawnedReal {
        voice_id: v_loud, ..
    } = pool.spawn(req(
        "s_loud",
        "sfx",
        "evt_a",
        0.0,
        2.0,
        StealBehavior::KillQuietest,
    ))
    else {
        panic!("loud");
    };
    let VoiceSpawnOutcome::SpawnedReal {
        voice_id: v_quiet, ..
    } = pool.spawn(req(
        "s_quiet",
        "sfx",
        "evt_b",
        -24.0,
        2.0,
        StealBehavior::KillQuietest,
    ))
    else {
        panic!("quiet");
    };
    // KillQuietest steals v_quiet.
    let VoiceSpawnOutcome::SpawnedReal { stolen, .. } = pool.spawn(req(
        "s_new",
        "ui",
        "evt_c",
        -6.0,
        40.0,
        StealBehavior::KillQuietest,
    )) else {
        panic!("new");
    };
    assert_eq!(stolen[0].voice_id, v_quiet);
    assert!(pool.voice(v_loud).is_some());

    // KillFarthest steals s_new (dist 40m > 2m).
    let VoiceSpawnOutcome::SpawnedReal { stolen: sf, .. } = pool.spawn(req(
        "s_near2",
        "world",
        "evt_d",
        -6.0,
        5.0,
        StealBehavior::KillFarthest,
    )) else {
        panic!("near2");
    };
    assert_eq!(sf[0].sound_id, "s_new");

    // StopTarget::Event removes matching event only; StopTarget::All clears remaining.
    assert_eq!(pool.stop(&StopTarget::Event("evt_a".to_string())), 1);
    assert_eq!(pool.real_count(), 1);
    assert_eq!(pool.stop(&StopTarget::All), 1);
    assert_eq!(pool.real_count(), 0);
}

#[test]
fn music_playlist_rollover_same_beat_in_bar_and_stop_fade() {
    let mut sys = build_120bpm_music_fixture(Quantization::NextBeat, false);
    sys.states[0].segments = vec!["seg_a".to_string(), "seg_b".to_string()];
    sys.states[0].playlist_mode = PlaylistMode::Loop;
    sys.transitions[0].destination_entry = EntryMode::SameBeatInBar;

    // 1. Multi-segment playlist rolls over cleanly at seg_a exit (8.0s).
    let script_roll = ParameterScript {
        initial_state: Some("state_a".to_string()),
        initial_rtpcs: BTreeMap::new(),
        commands: vec![ScriptCommand::Stop {
            time_s: 10.0,
            fade_out_s: 1.0,
        }],
        duration_s: 12.0,
        sample_step_s: 0.5,
    };
    let sched_roll = AdaptiveMusicScheduler::schedule_script(sys.clone(), &script_roll, 99);
    let at_8_5 = sched_roll
        .timeline
        .iter()
        .find(|p| (p.time_s - 8.5).abs() < 1e-6)
        .unwrap();
    assert_eq!(at_8_5.segment_id.as_deref(), Some("seg_b"));
    let during_stop = sched_roll
        .timeline
        .iter()
        .find(|p| (p.time_s - 10.5).abs() < 1e-6)
        .unwrap();
    assert!(during_stop.segment_id.is_none());
    assert!(during_stop.outgoing_segment.is_some());
    let after_stop = sched_roll
        .timeline
        .iter()
        .find(|p| (p.time_s - 11.5).abs() < 1e-6)
        .unwrap();
    assert!(after_stop.outgoing_segment.is_none());

    // 2. EntryMode::SameBeatInBar preserves beat 3 when switching at t=1.0s (beat 3 of bar 1).
    let script_sync = ParameterScript {
        initial_state: Some("state_a".to_string()),
        initial_rtpcs: BTreeMap::new(),
        commands: vec![ScriptCommand::SetState {
            time_s: 0.7,
            state: "state_b".to_string(),
        }],
        duration_s: 2.0,
        sample_step_s: 0.5,
    };
    let sched_sync = AdaptiveMusicScheduler::schedule_script(sys, &script_sync, 99);
    let at_entry = sched_sync
        .timeline
        .iter()
        .find(|p| (p.time_s - 1.0).abs() < 1e-6)
        .unwrap();
    assert_eq!(at_entry.segment_id.as_deref(), Some("seg_b"));
    assert_eq!(at_entry.bar, 1);
    assert!((at_entry.beat - 3.0).abs() < 1e-6);
}
