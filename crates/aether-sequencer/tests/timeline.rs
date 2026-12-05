use aether_sequencer::*;

fn sequence(id: &str, duration: Tick, tracks: Vec<Track>) -> Sequence {
    Sequence {
        id: id.into(),
        duration,
        playback_range: TimeRange::new(0, duration),
        tracks,
    }
}

fn curve(keys: &[(Tick, f64)]) -> Curve {
    Curve::new(
        keys.iter()
            .map(|&(tick, value)| CurveKey::linear(tick, value))
            .collect(),
    )
    .unwrap()
}

fn key<T>(tick: Tick, value: T) -> Key<T> {
    Key { tick, value }
}

fn event(tick: Tick, name: &str) -> Key<Event> {
    key(
        tick,
        Event {
            name: name.into(),
            argument: None,
        },
    )
}

fn cut(start: Tick, end: Tick, camera: &str) -> CameraCut {
    CameraCut {
        range: TimeRange::new(start, end),
        binding: camera.into(),
    }
}

fn clip(start: Tick, end: Tick, asset: &str, source_start: Tick, rate: Rate) -> MediaClip {
    MediaClip {
        range: TimeRange::new(start, end),
        asset: asset.into(),
        source_start,
        rate,
    }
}

fn sub(start: Tick, end: Tick, child: &str, source_start: Tick, rate: Rate) -> Subsequence {
    Subsequence {
        range: TimeRange::new(start, end),
        sequence: child.into(),
        source_start,
        rate,
    }
}

fn property(path: &str, channel: PropertyChannel) -> Track {
    Track::Property(PropertyTrack {
        binding: "actor".into(),
        path: path.into(),
        channel,
    })
}

#[test]
fn evaluates_every_track_and_resolves_outputs_at_boundaries() {
    let asset = sequence(
        "master",
        20,
        vec![
            Track::Transform(TransformTrack {
                binding: "actor".into(),
                translation: Some([
                    curve(&[(0, 0.0), (20, 40.0)]),
                    curve(&[(0, 3.0)]),
                    curve(&[(0, 4.0)]),
                ]),
                rotation: Some(vec![
                    key(
                        0,
                        RotationKey {
                            xyzw: [0.0, 0.0, 0.0, 2.0],
                            hold: false,
                        },
                    ),
                    key(
                        10,
                        RotationKey {
                            xyzw: [0.0, 0.0, -1.0, 0.0],
                            hold: true,
                        },
                    ),
                    key(
                        15,
                        RotationKey {
                            xyzw: [0.0, 0.0, 0.0, 1.0],
                            hold: false,
                        },
                    ),
                ]),
                scale: None,
            }),
            Track::Transform(TransformTrack {
                binding: "actor".into(),
                translation: None,
                rotation: None,
                scale: Some([curve(&[(0, 1.0)]), curve(&[(0, 2.0)]), curve(&[(0, 3.0)])]),
            }),
            property(
                "strength",
                PropertyChannel::Scalar(curve(&[(0, 0.0), (10, 0.5)])),
            ),
            property(
                "strength",
                PropertyChannel::Scalar(curve(&[(0, 0.0), (10, 1.0)])),
            ),
            property(
                "color",
                PropertyChannel::Vec3([
                    curve(&[(0, 1.0)]),
                    curve(&[(0, 0.5)]),
                    curve(&[(0, 0.25)]),
                ]),
            ),
            property(
                "active",
                PropertyChannel::Bool(vec![key(3, false), key(5, true)]),
            ),
            property(
                "variant",
                PropertyChannel::Integer(vec![key(0, -4), key(6, i64::MAX)]),
            ),
            property(
                "label",
                PropertyChannel::Text(vec![key(0, "a".into()), key(5, "b".into())]),
            ),
            Track::Event(vec![event(5, "beat"), event(5, "second")]),
            Track::CameraCut(vec![
                cut(0, 5, "wide"),
                cut(5, 10, "wide"),
                cut(12, 20, "tight"),
            ]),
            Track::Audio(vec![AudioSection {
                clip: clip(1, 12, "music", 3, Rate::ONE),
                gain: 0.25,
            }]),
            Track::Audio(vec![AudioSection {
                clip: clip(4, 8, "voice", 9, Rate::new(2, 1)),
                gain: 1.0,
            }]),
            Track::Animation {
                binding: "actor".into(),
                sections: vec![AnimationSection {
                    clip: clip(2, 18, "walk", 7, Rate::new(1, 2)),
                    weight: 0.75,
                }],
            },
            Track::Visibility {
                binding: "actor".into(),
                keys: vec![key(0, true), key(5, false)],
            },
            Track::Fade(vec![FadeSection {
                range: TimeRange::new(2, 8),
                color: [0.0; 3],
                opacity: curve(&[(2, 0.0), (8, 1.0)]),
            }]),
        ],
    );
    let json = serde_json::to_string(&asset).unwrap();
    let restored = serde_json::from_str::<Sequence>(&json).unwrap();
    assert_eq!(asset, restored);
    let library = SequenceLibrary::new([restored]).unwrap();
    let timeline = library.timeline("master").unwrap();
    let frame = timeline.evaluate(5);
    assert_eq!(
        frame.transforms["actor"].translation,
        Some([10.0, 3.0, 4.0])
    );
    assert_eq!(frame.transforms["actor"].scale, Some([1.0, 2.0, 3.0]));
    let rotation = frame.transforms["actor"].rotation.unwrap();
    assert!((rotation[2] + std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
    assert!((rotation[3] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
    assert_eq!(
        timeline.evaluate(12).transforms["actor"].rotation.unwrap(),
        [0.0, 0.0, -1.0, 0.0]
    );
    assert_eq!(
        frame.properties[&("actor", "strength")],
        PropertyValue::Scalar(0.5)
    );
    assert_eq!(
        frame.properties[&("actor", "color")],
        PropertyValue::Vec3([1.0, 0.5, 0.25])
    );
    assert_eq!(
        frame.properties[&("actor", "active")],
        PropertyValue::Bool(true)
    );
    assert_eq!(
        frame.properties[&("actor", "variant")],
        PropertyValue::Integer(-4)
    );
    assert_eq!(
        frame.properties[&("actor", "label")],
        PropertyValue::Text("b")
    );
    let camera = frame.camera.unwrap();
    assert_eq!(camera.binding, "wide");
    assert_ne!(camera.path, timeline.evaluate(4).camera.unwrap().path);
    assert!(timeline.evaluate(10).camera.is_none());
    assert_eq!(timeline.evaluate(12).camera.unwrap().binding, "tight");
    assert_eq!(
        frame
            .audio
            .iter()
            .map(|sample| (sample.media.asset, sample.media.source_tick, sample.gain))
            .collect::<Vec<_>>(),
        [("music", 7, 0.25), ("voice", 11, 1.0)]
    );
    assert_eq!(frame.animation[0].media.asset, "walk");
    assert_eq!(frame.animation[0].media.source_tick, 8);
    assert_eq!(frame.animation[0].weight, 0.75);
    assert!(!frame.visibility["actor"]);
    assert_eq!(frame.fade.unwrap().opacity, 0.5);
    assert!(timeline.evaluate(8).fade.is_none());
    assert_eq!(
        timeline.evaluate(-1),
        Frame {
            tick: -1,
            ..Frame::default()
        }
    );
    assert_eq!(
        timeline.evaluate(20),
        Frame {
            tick: 20,
            ..Frame::default()
        }
    );
    assert_eq!(
        timeline
            .events_in(TimeRange::new(5, 6))
            .iter()
            .map(|event| event.event.name.as_str())
            .collect::<Vec<_>>(),
        ["beat", "second"]
    );
}

#[test]
fn nested_instances_retime_state_and_deliver_fast_and_slow_events() {
    let leaf = sequence(
        "leaf",
        8,
        vec![
            Track::Event(
                (0..8)
                    .map(|tick| event(tick, &format!("leaf-{tick}")))
                    .collect(),
            ),
            property(
                "strength",
                PropertyChannel::Scalar(curve(&[(0, 0.0), (8, 8.0)])),
            ),
            Track::Audio(vec![AudioSection {
                clip: clip(0, 8, "sfx", 10, Rate::new(3, 2)),
                gain: 0.5,
            }]),
        ],
    );
    let child = sequence(
        "child",
        14,
        vec![
            Track::Subsequence(vec![sub(6, 14, "leaf", 2, Rate::new(1, 2))]),
            Track::Event(vec![
                event(6, "child-start"),
                event(7, "child-skip"),
                event(13, "child-tail"),
            ]),
        ],
    );
    let root = sequence(
        "master",
        30,
        vec![
            Track::Event(vec![event(10, "parent")]),
            Track::Subsequence(vec![
                sub(10, 14, "child", 6, Rate::new(2, 1)),
                sub(20, 24, "child", 6, Rate::new(2, 1)),
            ]),
        ],
    );
    let library = SequenceLibrary::new([root, leaf, child]).unwrap();
    let timeline = library.timeline("master").unwrap();
    let state = timeline.evaluate(11);
    let replay = timeline.evaluate(21);
    assert_eq!(
        state.properties[&("actor", "strength")],
        PropertyValue::Scalar(3.0)
    );
    assert_eq!(state.properties, replay.properties);
    assert_eq!(state.audio[0].media.source_tick, 14);
    assert_eq!(state.audio[0].media.rate, 1.5);
    assert_ne!(state.audio[0].media.path, replay.audio[0].media.path);
    assert!(timeline.evaluate(14).audio.is_empty());
    let events = timeline.events_in(TimeRange::new(10, 14));
    let names: Vec<_> = events
        .iter()
        .map(|event| (event.tick, event.event.name.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            (10, "parent"),
            (10, "leaf-2"),
            (10, "child-start"),
            (10, "child-skip"),
            (11, "leaf-3"),
            (12, "leaf-4"),
            (13, "leaf-5"),
            (13, "child-tail"),
        ]
    );
    assert_eq!(
        events[1].path,
        [
            TrackItem { track: 1, item: 0 },
            TrackItem { track: 0, item: 0 },
            TrackItem { track: 0, item: 2 },
        ]
    );
    assert_eq!(
        timeline.events_in(TimeRange::new(20, 24)).len(),
        names.len() - 1
    );

    let mut playback = Playback::with_range(timeline, TimeRange::new(10, 14)).unwrap();
    assert_eq!(playback.advance(0).events, events[..4]);
    assert!(playback.advance(0).events.is_empty());
    assert_eq!(playback.advance(1).frame, state);
    assert_eq!(playback.scrub(13), timeline.evaluate(13));
    assert!(playback.advance(100).events.is_empty());
    assert!(playback.is_finished());
    assert_eq!(playback.scrub(-100).tick, 10);
    assert_eq!(playback.advance(u64::MAX).events, events[4..]);
    playback.restart();
    assert_eq!(playback.advance(u64::MAX).events, events);
}

#[test]
fn fixed_sample_sweeps_are_history_independent_and_events_partition_exactly() {
    let mut left = CurveKey::linear(0, -2.0);
    left.interpolation = Interpolation::WeightedBezier;
    left.outgoing = Tangent {
        slope: 1_000.0,
        weight: 0.1,
    };
    let scalar = Curve::new(vec![left, CurveKey::linear(256, 9.0)]).unwrap();
    let leaf = sequence(
        "leaf",
        256,
        vec![
            Track::Event((0..256).map(|tick| event(tick, "mark")).collect()),
            property("x", PropertyChannel::Scalar(scalar)),
        ],
    );
    for (numerator, denominator) in [(1, 1), (2, 3), (3, 2), (1, 11), (11, 1)] {
        let library = SequenceLibrary::new([
            sequence(
                "root",
                64,
                vec![Track::Subsequence(vec![sub(
                    3,
                    22,
                    "leaf",
                    7,
                    Rate::new(numerator, denominator),
                )])],
            ),
            leaf.clone(),
        ])
        .unwrap();
        let timeline = library.timeline("root").unwrap();
        let whole = timeline.events_in(TimeRange::new(0, 64));
        let projected: Vec<_> = (7..256)
            .filter_map(|tick| {
                let root_tick = 3 + (tick - 7) * i64::from(denominator) / i64::from(numerator);
                (root_tick < 22).then_some((root_tick, tick as usize))
            })
            .collect();
        assert_eq!(
            whole
                .iter()
                .map(|occurrence| (occurrence.tick, occurrence.path[1].item))
                .collect::<Vec<_>>(),
            projected
        );
        let split: Vec<_> = (0..64)
            .flat_map(|tick| timeline.events_in(TimeRange::new(tick, tick + 1)))
            .collect();
        assert_eq!(whole, split);
        let expected: Vec<_> = (0..64).map(|tick| timeline.evaluate(tick)).collect();
        let mut playhead = Playback::new(timeline);
        for i in 0..256 {
            let tick = (i * 37 + 11) % 64;
            let sampled = playhead.scrub(tick);
            let reference = &expected[tick as usize];
            assert_eq!(&sampled, reference);
            if let Some(PropertyValue::Scalar(value)) = sampled.properties.get(&("actor", "x")) {
                let PropertyValue::Scalar(reference_value) = reference.properties[&("actor", "x")]
                else {
                    unreachable!()
                };
                assert_eq!(value.to_bits(), reference_value.to_bits());
            }
        }
    }
}

#[test]
fn rejects_invalid_track_data_with_asset_and_track_context() {
    let bad_tracks = [
        (
            Track::CameraCut(vec![cut(0, 5, "a"), cut(4, 8, "b")]),
            "AE-SQ-0001",
        ),
        (
            Track::Audio(vec![AudioSection {
                clip: clip(0, 4, "audio", i64::MAX - 1, Rate::ONE),
                gain: 1.0,
            }]),
            "AE-SQ-0001",
        ),
        (
            Track::Audio(vec![AudioSection {
                clip: clip(0, 4, "audio", 0, Rate::new(1, 0)),
                gain: 1.0,
            }]),
            "AE-SQ-0001",
        ),
        (
            Track::Audio(vec![AudioSection {
                clip: clip(0, 4, "audio", 0, Rate::ONE),
                gain: f64::INFINITY,
            }]),
            "AE-SQ-0003",
        ),
        (Track::Event(vec![event(8, "exclusive")]), "AE-SQ-0002"),
        (
            Track::Visibility {
                binding: "actor".into(),
                keys: vec![],
            },
            "AE-SQ-0002",
        ),
        (
            Track::Visibility {
                binding: "actor".into(),
                keys: vec![key(1, true), key(1, false)],
            },
            "AE-SQ-0002",
        ),
        (
            Track::Transform(TransformTrack {
                binding: "actor".into(),
                translation: None,
                rotation: Some(vec![key(
                    0,
                    RotationKey {
                        xyzw: [0.0; 4],
                        hold: false,
                    },
                )]),
                scale: None,
            }),
            "AE-SQ-0002",
        ),
        (
            property(" ", PropertyChannel::Scalar(curve(&[(0, 0.0)]))),
            "AE-SQ-0003",
        ),
    ];
    for (track, code) in bad_tracks {
        let error = SequenceLibrary::new([sequence("broken", 8, vec![track])]).unwrap_err();
        let diagnostic = error.diagnostic();
        assert_eq!(diagnostic.code, code);
        assert_eq!(diagnostic.asset.as_deref(), Some("broken"));
        assert_eq!(diagnostic.span.as_deref(), Some("tracks[0]"));
    }
    assert!(SequenceLibrary::new([sequence("no-duration", 0, vec![])]).is_err());
    assert!(SequenceLibrary::new([sequence(" ", 8, vec![])]).is_err());
    assert!(
        SequenceLibrary::new([sequence("dup", 1, vec![]), sequence("dup", 1, vec![])]).is_err()
    );
}

#[test]
fn validates_subsequence_references_extents_cycles_and_depth() {
    let reference = |id: &str, child: &str| {
        sequence(
            id,
            4,
            vec![Track::Subsequence(vec![sub(0, 4, child, 0, Rate::ONE)])],
        )
    };
    assert!(SequenceLibrary::new([reference("a", "missing")])
        .unwrap_err()
        .to_string()
        .contains("does not resolve"));
    assert!(
        SequenceLibrary::new([reference("a", "b"), reference("b", "a")])
            .unwrap_err()
            .to_string()
            .contains("cycle")
    );
    assert!(SequenceLibrary::new([reference("a", "a")])
        .unwrap_err()
        .to_string()
        .contains("cycle"));
    assert!(
        SequenceLibrary::new([reference("a", "b"), sequence("b", 3, vec![])])
            .unwrap_err()
            .to_string()
            .contains("exceeds source")
    );
    for reverse in [false, true] {
        let id = |i: usize| format!("{:02}", if reverse { MAX_SEQUENCE_DEPTH - i } else { i });
        let chain = |depth| {
            (0..depth)
                .map(|i| {
                    if i + 1 == depth {
                        sequence(&id(i), 4, vec![])
                    } else {
                        reference(&id(i), &id(i + 1))
                    }
                })
                .collect::<Vec<_>>()
        };
        assert!(SequenceLibrary::new(chain(MAX_SEQUENCE_DEPTH)).is_ok());
        assert!(SequenceLibrary::new(chain(MAX_SEQUENCE_DEPTH + 1))
            .unwrap_err()
            .to_string()
            .contains("nesting"));
    }
}

#[test]
fn single_tick_playback_and_empty_event_queries_handle_tick_limits() {
    let end = Tick::MAX;
    let asset = sequence(
        "root",
        end,
        vec![Track::Event(vec![event(end - 1, "last")])],
    );
    let library = SequenceLibrary::new([asset]).unwrap();
    let timeline = library.timeline("root").unwrap();
    let mut playback = Playback::with_range(timeline, TimeRange::new(end - 1, end)).unwrap();
    assert!(!playback.is_finished());
    assert_eq!(playback.advance(u64::MAX).events.len(), 1);
    assert!(playback.is_finished());
    assert!(playback.advance(u64::MAX).events.is_empty());
    assert!(timeline
        .events_in(TimeRange::new(end, Tick::MIN))
        .is_empty());
    assert!(Playback::with_range(timeline, TimeRange::new(end, end)).is_err());
}
